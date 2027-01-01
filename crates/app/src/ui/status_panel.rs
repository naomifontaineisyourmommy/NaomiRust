//! Emoji statuses: the panel that drops from our own status and changes it
//! (`Info::Profile::EmojiStatusPanel`), and the box a click on another person's
//! status opens (ours: without tdesktop's list of the Premium features).

use std::cell::{Cell as StdCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;

use gpui::{
    AnyElement, AppContext, Bounds, Context, Div, Entity, Focusable, FontWeight,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, ScrollHandle,
    StatefulInteractiveElement, Styled, StyledImage, Window, canvas, div, img, point,
    prelude::FluentBuilder, size,
};

use tdr_data::emoji_sets::{SetRef, StatusChoice, StatusLists};
use tdr_data::tdr_storage::PeerKey;

use super::emoji_panel::{self as panel, ListLayout};
use super::info::words::{self, Lines, Run};
use super::layers::LayerBox;
use super::{Area, MainView, c, text_width_emoji};
use crate::bridge::{Command, EmojiSet, PeerBadge};
use crate::icons::{Icon, icon};
use crate::popup_menu::{Entry as MenuEntry, MenuAction, PopupMenu};
use crate::scale::{self, lg, px};

/// `emojiPanMinHeight` with the footer over the list and the round corners under it;
/// half of it at least.
const HEIGHT: f32 = panel::FOOTER + panel::PAN_MIN_HEIGHT + RADIUS;
const MIN_HEIGHT: f32 = panel::FOOTER + panel::PAN_MIN_HEIGHT / 2. + RADIUS;
const RADIUS: f32 = panel::PAN_RADIUS;
/// `kLimitFirstRow`.
const FIRST_ROW: usize = 8;
const MARGIN: f32 = 8.;
const SHOW_MS: f32 = 200.;
const HIDE_MS: f32 = 120.;
const FLY_MS: f32 = 350.;
/// `kCustomSearchLimit`.
const FOUND_LIMIT: usize = 256;

/// Where our status stands: what the panel drops from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum StatusSpot {
    Menu,
    Settings,
    Profile,
}

type Spots = Rc<RefCell<HashMap<StatusSpot, Bounds<Pixels>>>>;

struct Opened {
    spot: StatusSpot,
    since: Instant,
    hiding: Option<Instant>,
}

struct Flight {
    choice: Option<i64>,
    from: Bounds<Pixels>,
    to: StatusSpot,
    since: Instant,
}

/// The box about a person's status.
struct StatusBox {
    peer: PeerKey,
    status: Option<i64>,
    set: Option<SetRef>,
    loaded: Option<EmojiSet>,
}

#[derive(Default)]
pub(super) struct StatusUi {
    lists: StatusLists,
    asked: bool,
    open: Option<Opened>,
    flight: Option<Flight>,
    spots: Spots,
    cells: Rc<RefCell<HashMap<Option<i64>, Bounds<Pixels>>>>,
    pub(super) scroll: ScrollHandle,
    search: Option<Entity<crate::text_input::TextInput>>,
    query: String,
    over: StdCell<Option<usize>>,
    about: Option<StatusBox>,
    tabs: RefCell<Tabs>,
}

/// The footer (`StickersListFooter`), which stands over the list here.
#[derive(Default)]
struct Tabs {
    /// The section shown, and where its mark slides from.
    shown: usize,
    from: Option<(f32, Instant)>,
    scroll: f32,
    /// The icons go so that the shown one is in the middle.
    moving: Option<(f32, f32, Instant)>,
}

impl Tabs {
    fn left(section: usize) -> f32 {
        lg(panel::ICON_SKIP) + section as f32 * lg(panel::ICON_WIDTH)
    }

    fn part(at: Instant, ms: f32) -> f32 {
        (at.elapsed().as_secs_f32() * 1000. / ms).min(1.)
    }

    /// Where the mark is now, before the icons' own shift.
    fn mark(&self) -> f32 {
        let to = Self::left(self.shown);
        let Some((from, at)) = self.from else {
            return to;
        };
        let t = Self::part(at, panel::SELECTION_MS);
        if t < 1. {
            crate::repaint::after_ms(8);
        }
        crate::anim::mix(from, to, crate::anim::ease_out_circ(t))
    }

    /// The list shows `section` of `count` in a panel `width` wide.
    fn follow(&mut self, section: usize, count: usize, width: f32) {
        let most = (Self::left(count) + lg(panel::ICON_SKIP) - width).max(0.);
        if section != self.shown {
            self.from = Some((self.mark(), Instant::now()));
            self.shown = section;
            let middle = Self::left(section) + lg(panel::ICON_WIDTH) / 2. - width / 2.;
            self.moving = Some((self.scroll, middle.clamp(0., most), Instant::now()));
        }
        if let Some((from, to, at)) = self.moving {
            let t = Self::part(at, panel::ICON_MOVE_MS);
            self.scroll = crate::anim::mix(from, to, t);
            if t < 1. {
                crate::repaint::after_ms(8);
            } else {
                self.moving = None;
            }
        }
        self.scroll = self.scroll.clamp(0., most);
    }
}

impl StatusUi {
    /// Whether the panel takes keys and clicks.
    pub(super) fn shown(&self) -> bool {
        self.open.as_ref().is_some_and(|o| o.hiding.is_none())
    }

    fn choice(&self, doc: i64) -> StatusChoice {
        let own = (self.lists.collectibles.iter()).find(|s| s.document() == doc);
        own.cloned().unwrap_or_else(|| StatusChoice::custom(doc))
    }
}

/// What a tab shows.
#[derive(Clone, Copy)]
enum Tab {
    Recent,
    Collectibles,
    /// A set's emoji.
    Set(i64),
}

struct Section {
    tab: Tab,
    title: Option<String>,
    cells: Vec<Option<i64>>,
}

/// `EmojiListWidget` in the status mode: no status, then the colored ones, the
/// recent and the usual, each once.
fn first_section(lists: &StatusLists, current: Option<i64>) -> Vec<Option<i64>> {
    let mut seen = HashSet::new();
    let colored = lists.colored.iter().take(FIRST_ROW - 1);
    let mut list: Vec<i64> = (colored.chain(&lists.recent).chain(&lists.defaults).copied())
        .filter(|id| seen.insert(*id))
        .collect();
    list.extend(current.filter(|id| !seen.contains(id)));
    std::iter::once(None)
        .chain(list.into_iter().map(Some))
        .collect()
}

impl MainView {
    fn own_status(&self, cx: &gpui::App) -> PeerBadge {
        let accounts = self.accounts.read(cx);
        let me = accounts.active().and_then(|s| s.me.as_ref());
        me.map(|m| m.badge).unwrap_or_default()
    }

    fn have_premium(&self, cx: &gpui::App) -> bool {
        let accounts = self.accounts.read(cx);
        let me = accounts.active().and_then(|s| s.me.as_ref());
        me.is_some_and(|m| m.premium)
    }

    /// Over a status in a name: remembers where it is and opens the panel.
    pub(super) fn status_spot(
        &self,
        spot: StatusSpot,
        (left, top, w, h): (f32, f32, f32, f32),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let spots = self.status.spots.clone();
        div()
            .id(("own-status", spot as usize))
            .absolute()
            .left(gpui::px(left))
            .top(gpui::px(top))
            .w(gpui::px(w))
            .h(gpui::px(h))
            .cursor_pointer()
            .child(
                canvas(
                    move |bounds, _, _| {
                        spots.borrow_mut().insert(spot, bounds);
                    },
                    |_, _, _, _| {},
                )
                .size_full(),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.change_status(spot, window, cx);
                cx.notify();
            }))
            .into_any_element()
    }

    /// "Set Emoji Status": the panel, or Premium without it.
    pub(super) fn change_status(
        &mut self,
        spot: StatusSpot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.have_premium(cx) {
            self.layers.hide_all();
            self.show_premium();
            return;
        }
        if self.status.shown() {
            self.hide_status_panel(window, cx);
            return;
        }
        if !self.status.asked {
            self.status.asked = true;
            let _ = self.commands.send(Command::LoadStatuses);
        }
        self.ensure_emoji_sets();
        self.refresh_emoji_keywords();
        self.status.query.clear();
        self.status
            .scroll
            .set_offset(point(gpui::px(0.), gpui::px(0.)));
        *self.status.tabs.borrow_mut() = Tabs::default();
        let field = match &self.status.search {
            Some(field) => field.clone(),
            None => {
                let palette = self.palette();
                let field = cx.new(|cx| {
                    let mut field = crate::text_input::TextInput::new("Search", palette, cx);
                    field.set_single_line(true);
                    field
                });
                cx.observe(&field, |this, field, cx| {
                    let query = field.read(cx).text();
                    if query != this.status.query {
                        this.status.query = query;
                        let top = point(gpui::px(0.), gpui::px(0.));
                        this.status.scroll.set_offset(top);
                    }
                    cx.notify();
                })
                .detach();
                self.status.search = Some(field.clone());
                field
            }
        };
        field.update(cx, |f, cx| f.set_text(String::new(), cx));
        window.focus(&field.focus_handle(cx));
        self.status.open = Some(Opened {
            spot,
            since: Instant::now(),
            hiding: None,
        });
    }

    pub(super) fn hide_status_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = self.status.open.as_mut().filter(|o| o.hiding.is_none()) {
            open.hiding = Some(Instant::now());
            window.focus(&self.focus);
            cx.notify();
        }
    }

    pub(super) fn statuses_came(&mut self, lists: StatusLists) {
        self.status.lists = lists;
    }

    /// Sets the status `doc` (none: only the star is left) for `seconds` or forever.
    pub(super) fn set_status(
        &mut self,
        doc: Option<i64>,
        seconds: Option<i32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from = self.status.cells.borrow().get(&doc).copied();
        if let (Some(from), Some(open)) = (from, &self.status.open) {
            self.status.flight = Some(Flight {
                choice: doc,
                from,
                to: open.spot,
                since: Instant::now(),
            });
        }
        let choice = doc.map(|doc| self.status.choice(doc));
        let _ = (self.commands).send(Command::SetEmojiStatus { choice, seconds });
        self.hide_status_panel(window, cx);
    }

    fn status_sections(&self, cx: &gpui::App) -> Vec<Section> {
        let current = match self.own_status(cx) {
            PeerBadge::Status { id, .. } => Some(id),
            _ => None,
        };
        let lists = &self.status.lists;
        let first = first_section(lists, current);
        let mut sections = vec![Section {
            tab: Tab::Recent,
            title: None,
            cells: first,
        }];
        if !lists.collectibles.is_empty() {
            sections.push(Section {
                tab: Tab::Collectibles,
                title: Some("Collectibles".into()),
                cells: (lists.collectibles.iter())
                    .map(|c| Some(c.document()))
                    .collect(),
            });
        }
        let sets = self.emoji_panel.sets.iter().filter(|s| s.installed);
        sections.extend(sets.map(|s| Section {
            tab: Tab::Set(s.icon()),
            title: Some(s.title().to_string()),
            cells: s.emoji.iter().copied().map(Some).collect(),
        }));
        let query = self.status.query.trim();
        if query.is_empty() {
            return sections;
        }
        let (_, found) = crate::emoji_suggest::search_emoji(query);
        let mut seen = HashSet::new();
        let cells = (sections.iter().flat_map(|s| s.cells.iter()))
            .filter(|cell| {
                cell.is_some_and(|id| {
                    let info = crate::custom_emoji::info(id);
                    let known = info.and_then(|i| tdr_emoji::find(&i.alt).map(|(e, _)| e));
                    known.is_some_and(|e| found.contains(&e)) && seen.insert(id)
                })
            })
            .take(FOUND_LIMIT)
            .copied()
            .collect();
        vec![Section {
            tab: Tab::Recent,
            title: None,
            cells,
        }]
    }

    /// The panel, over everything but the menus.
    pub(super) fn render_status_panel(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let flight = self.render_status_flight(cx);
        let Some(panel) = self.status_panel(window, cx) else {
            return flight;
        };
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(panel)
                .children(flight)
                .into_any_element(),
        )
    }

    fn status_panel(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.status.open.as_ref()?;
        let spot = self.status.spots.borrow().get(&open.spot).copied()?;
        let ms = |at: Instant| at.elapsed().as_secs_f32() * 1000.;
        let shown = match open.hiding {
            Some(at) => 1. - (ms(at) / HIDE_MS).min(1.),
            None => (ms(open.since) / SHOW_MS).min(1.),
        };
        if shown <= 0. && open.hiding.is_some() {
            return None;
        }
        if shown < 1. || open.hiding.is_some() {
            crate::repaint::after_ms(8);
        }
        let p = self.palette();
        let view = window.viewport_size();
        let (vw, vh) = (f32::from(view.width), f32::from(view.height));
        let w = lg(panel::PAN_WIDTH).min(vw - 2. * lg(MARGIN));
        // `EmojiStatusPanel::show`: under the status, a little to its right.
        let badge_w = f32::from(spot.size.width);
        let right = f32::from(spot.left()) + 3. * badge_w;
        let left = (right - w).clamp(lg(MARGIN), (vw - w - lg(MARGIN)).max(lg(MARGIN)));
        let line = f32::from(scale::font(13.).line_height());
        let top = f32::from(spot.bottom()) - (line / 2.).floor() + lg(panel::PAN_MARGIN);
        let h = (vh - top - lg(MARGIN)).clamp(lg(MIN_HEIGHT), lg(HEIGHT));
        let top = top.min(vh - h - lg(MARGIN)).max(lg(MARGIN));
        let grown = crate::anim::ease_out_circ(shown);
        let shown_h = match open.hiding {
            Some(_) => h,
            None => h * (0.4 + 0.6 * grown),
        };

        let sections = self.status_sections(cx);
        let searching = !self.status.query.trim().is_empty();
        let list_w = Self::emoji_list_width(w);
        let head = lg(panel::FOOTER);
        let list_h = (h - head - lg(RADIUS)).max(0.);
        let counts: Vec<(usize, bool)> = sections.iter().map(|s| (s.cells.len(), false)).collect();
        let layout = ListLayout::new(list_w, &counts, list_h);
        let scrolled = -f32::from(self.status.scroll.offset().y);
        let (from, to) = (scrolled - h, scrolled + 2. * h);
        let mut content = div()
            .relative()
            .w(gpui::px(list_w))
            .h(gpui::px(layout.height));
        let status_fg: gpui::Hsla = c(self.badge_colors(false).status).into();
        let mut number = 0;
        for (s, section) in sections.iter().enumerate() {
            let top = layout.sections[s].top;
            if let Some(title) = &section.title
                && top + lg(panel::HEADER) > from
                && top < to
            {
                content = content.child(
                    div()
                        .absolute()
                        .left(gpui::px(lg(panel::HEADER_LEFT) - lg(RADIUS)))
                        .top(gpui::px(top + lg(panel::HEADER_TOP)))
                        .w(gpui::px(list_w - lg(panel::HEADER_LEFT)))
                        .text_size(scale::font(13.).size)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(p.emoji_pan_header_fg))
                        .child(crate::one_line::one_line(title.clone())),
                );
            }
            for (i, cell) in section.cells.iter().enumerate() {
                number += 1;
                let rect = layout.emoji_rect(s, i);
                let (cell_top, side) = (f32::from(rect.top()), f32::from(rect.size.height));
                if cell_top + side < from || cell_top > to {
                    continue;
                }
                content =
                    content.child(self.status_cell((number, *cell), rect, status_fg, window, cx));
            }
        }
        let shown_section = layout.section_at(scrolled);
        let footer = {
            let mut tabs = self.status.tabs.borrow_mut();
            if !searching {
                tabs.follow(shown_section, sections.len(), w);
            }
            let tops: Vec<f32> = layout.sections.iter().map(|s| s.top).collect();
            let list = if searching {
                Vec::new()
            } else {
                sections.iter().map(|s| s.tab).zip(tops).collect()
            };
            self.status_tabs(&tabs, list, w, window, cx)
        };
        let search = self.status.search.clone().map(|field| {
            let focus = field.clone();
            div()
                .id("status-search")
                .absolute()
                .left(px(panel::SEARCH_MARGIN[0]))
                .w(gpui::px(
                    list_w - lg(panel::SEARCH_MARGIN[0]) - lg(panel::SEARCH_MARGIN[2]),
                ))
                .top(px(panel::SEARCH_MARGIN[1]))
                .h(px(panel::SEARCH_HEIGHT))
                .rounded(px(panel::SEARCH_HEIGHT / 2.))
                .bg(c(p.window_bg_over))
                .flex()
                .items_center()
                .cursor_text()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    window.focus(&focus.focus_handle(cx));
                    cx.stop_propagation();
                })
                .child(
                    div()
                        .flex_none()
                        .size(px(panel::SEARCH_HEIGHT))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(Icon::EmojiSearch, p.emoji_icon_fg, window)),
                )
                .child(div().flex_1().h_full().flex().items_center().child(field))
        });
        let panel = div()
            .id("status-panel")
            .absolute()
            .left(gpui::px(left))
            .top(gpui::px(top))
            .w(gpui::px(w))
            .h(gpui::px(shown_h))
            .opacity(shown)
            .occlude()
            .rounded(px(RADIUS))
            .bg(c(p.emoji_pan_bg))
            .shadow(vec![gpui::BoxShadow {
                color: c(p.window_shadow_fg).into(),
                offset: point(gpui::px(0.), px(1.)),
                blur_radius: px(10.),
                spread_radius: gpui::px(0.),
            }])
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .id("status-scroll-area")
                    .absolute()
                    .left(px(RADIUS))
                    .top(gpui::px(head))
                    .w(gpui::px(w - lg(RADIUS)))
                    .h(gpui::px(list_h))
                    .on_hover(cx.listener(|this, over: &bool, _, cx| {
                        this.area_hovered(Area::Status, *over, cx);
                    }))
                    .on_scroll_wheel(cx.listener(|this, _, _, cx| {
                        this.scrolled(Area::Status, cx);
                    }))
                    .child(
                        div()
                            .id("status-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.status.scroll)
                            .child(content.children(search)),
                    )
                    .children(self.render_scrollbar(Area::Status, cx)),
            )
            .child(footer)
            .children([head, head + list_h - lg(1.)].map(|top| {
                div()
                    .absolute()
                    .left_0()
                    .top(gpui::px(top))
                    .w_full()
                    .h(px(1.))
                    .bg(c(p.shadow_fg))
            }));
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .when(open.hiding.is_none(), |d| {
                    d.occlude().on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.hide_status_panel(window, cx);
                        }),
                    )
                })
                .child(panel)
                .into_any_element(),
        )
    }

    /// The icons of the sections: a click shows its section.
    fn status_tabs(
        &self,
        tabs: &Tabs,
        list: Vec<(Tab, f32)>,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let (single, high) = (lg(panel::ICON_WIDTH), lg(panel::FOOTER));
        let area = lg(panel::ICON_AREA);
        let count = list.len();
        let mark = (count > 0).then(|| {
            div()
                .absolute()
                .left(gpui::px(
                    tabs.mark() - tabs.scroll + ((single - area) / 2.).floor(),
                ))
                .top(gpui::px(((high - area) / 2.).floor()))
                .size(gpui::px(area))
                .rounded(px(RADIUS))
                .bg(c(p.window_bg_over))
        });
        let text_fg: gpui::Hsla = c(p.window_fg).into();
        let icons = list.into_iter().enumerate().map(|(i, (tab, top))| {
            let color = if i == tabs.shown {
                p.emoji_sub_icon_fg_active
            } else {
                p.emoji_icon_fg
            };
            let glyph = match tab {
                Tab::Recent => icon(Icon::EmojiRecent, color, window).into_any_element(),
                Tab::Collectibles => icon(Icon::MenuUnique, color, window).into_any_element(),
                Tab::Set(id) => {
                    let device = crate::custom_emoji::size_large();
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            crate::custom_emoji::paint(id, bounds.origin, device, text_fg, window);
                        },
                    )
                    .size(gpui::px(device as f32 / scale::get()))
                    .into_any_element()
                }
            };
            div()
                .id(("status-tab", i))
                .absolute()
                .left(gpui::px(Tabs::left(i) - tabs.scroll))
                .top_0()
                .w(gpui::px(single))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(glyph)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let to = point(gpui::px(0.), gpui::px(-top));
                    this.status.scroll.set_offset(to);
                    this.scrolled(Area::Status, cx);
                    cx.notify();
                }))
        });
        div()
            .id("status-tabs")
            .absolute()
            .top_0()
            .left_0()
            .w(gpui::px(width))
            .h(gpui::px(high))
            .rounded_t(px(RADIUS))
            .overflow_hidden()
            .children(mark)
            .children(icons)
            .on_scroll_wheel(cx.listener(|this, e: &gpui::ScrollWheelEvent, window, cx| {
                cx.stop_propagation();
                let d = e.delta.pixel_delta(window.line_height());
                let by = if d.x.abs() > d.y.abs() { d.x } else { d.y };
                let mut tabs = this.status.tabs.borrow_mut();
                tabs.moving = None;
                tabs.scroll = (tabs.scroll - f32::from(by)).max(0.);
                cx.notify();
            }))
            .into_any_element()
    }

    fn status_cell(
        &self,
        (number, cell): (usize, Option<i64>),
        rect: Bounds<Pixels>,
        color: gpui::Hsla,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette();
        let cells = self.status.cells.clone();
        let picture = match cell {
            None => {
                icon(Icon::PremiumStar, self.badge_colors(false).status, window).into_any_element()
            }
            Some(id) => {
                let device = crate::custom_emoji::size_large();
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        crate::custom_emoji::paint(id, bounds.origin, device, color, window);
                    },
                )
                .size(gpui::px(device as f32 / scale::get()))
                .into_any_element()
            }
        };
        let over = self.status.over.get() == Some(number);
        div()
            .id(("status-cell", number))
            .absolute()
            .left(rect.left())
            .top(rect.top())
            .w(rect.size.width)
            .h(rect.size.height)
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .child(
                canvas(
                    move |bounds, _, _| {
                        cells.borrow_mut().insert(cell, bounds);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .when(over, |d| {
                let (w, h) = (lg(panel::AREA.0), lg(panel::AREA.1));
                let middle = |all: Pixels, own: f32| ((f32::from(all) - own) / 2.).floor();
                d.child(
                    div()
                        .absolute()
                        .left(gpui::px(middle(rect.size.width, w)))
                        .top(gpui::px(middle(rect.size.height, h)))
                        .w(gpui::px(w))
                        .h(gpui::px(h))
                        .rounded(px(RADIUS))
                        .bg(c(p.window_bg_over)),
                )
            })
            .child(div().relative().child(picture))
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                if *over {
                    this.status.over.set(Some(number));
                } else if this.status.over.get() == Some(number) {
                    this.status.over.set(None);
                }
                cx.notify();
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.set_status(cell, None, window, cx);
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    let Some(id) = cell else { return };
                    // `fillEmojiStatusMenu`.
                    let times = [
                        ("1 hour", 3600),
                        ("8 hours", 8 * 3600),
                        ("1 day", 24 * 3600),
                        ("1 week", 7 * 24 * 3600),
                    ];
                    let entries = (times.iter())
                        .map(|(name, seconds)| {
                            MenuEntry::item(
                                &format!("Set Status for {name}"),
                                None,
                                true,
                                MenuAction::StatusFor(id, *seconds),
                            )
                        })
                        .collect();
                    this.open_popup(PopupMenu::new(entries, false, event.position));
                    cx.notify();
                }),
            )
    }

    /// The chosen status flies to its place (`EmojiFlyAnimation`).
    fn render_status_flight(&self, _: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.status.flight.as_ref()?;
        let to = self.status.spots.borrow().get(&f.to).copied()?;
        let t = f.since.elapsed().as_secs_f32() * 1000. / FLY_MS;
        let id = f.choice.filter(|_| t < 1.)?;
        crate::repaint::after_ms(8);
        let e = crate::anim::ease_out_quint(t);
        let (a, b) = (f.from.center(), to.center());
        let device = crate::custom_emoji::size_large();
        let large = device as f32 / scale::get();
        let small = crate::custom_emoji::size_normal() as f32 / scale::get();
        let side = large + (small - large) * e;
        let x = f32::from(a.x) + (f32::from(b.x) - f32::from(a.x)) * e;
        // A small arc.
        let arc = -lg(30.) * 4. * e * (1. - e);
        let y = f32::from(a.y) + (f32::from(b.y) - f32::from(a.y)) * e + arc;
        let color: gpui::Hsla = c(self.badge_colors(false).status).into();
        let area = Bounds::new(
            point(gpui::px(x - side / 2.), gpui::px(y - side / 2.)),
            size(gpui::px(side), gpui::px(side)),
        );
        Some(
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    crate::custom_emoji::paint_still_in(id, device, area, color, window);
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element(),
        )
    }

    // ----- Another person's status -----

    /// A click on `peer`'s status in the profile (`ShowEmojiStatusPremium`).
    pub(super) fn show_status_box(&mut self, peer: PeerKey, status: Option<i64>) {
        let set = status
            .and_then(crate::custom_emoji::info)
            .and_then(|i| i.set)
            .map(|(id, hash)| SetRef::Id(id, hash));
        if let Some(set) = &set {
            let _ = self.commands.send(Command::LoadEmojiSet(set.clone()));
        }
        self.status.about = Some(StatusBox {
            peer,
            status,
            set,
            loaded: None,
        });
        self.layers.show_layer(LayerBox::Status);
    }

    pub(super) fn status_set_came(&mut self, set: &SetRef, found: Option<&EmojiSet>) {
        if let Some(about) = &mut self.status.about
            && about.set.as_ref() == Some(set)
        {
            about.loaded = found.cloned();
        }
    }

    pub(super) fn render_status_box(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        const BOX: f32 = 364.;
        const STICKER: f32 = 104.;
        const TOP: f32 = 34.;
        let p = self.palette();
        let width = lg(BOX);
        let frame = self.gift_frame(width, window);
        let Some(about) = &self.status.about else {
            return frame.into_any_element();
        };
        let name = self
            .person_item(about.peer, cx)
            .map(|item| item.name.clone())
            .unwrap_or_default();
        let link = c(p.window_active_text_fg);
        let title = match (about.status, &about.loaded) {
            (None, _) => vec![Run::new(format!(
                "{name} is a subscriber of Telegram Premium."
            ))],
            (Some(_), Some(set)) => {
                let view = cx.weak_entity();
                let target = about.set.clone();
                let first = set.emoji.first().map(|d| d.id);
                let icon = set.info.thumb_document_id.or(first).unwrap_or(0);
                vec![
                    Run::new(format!("{name} set this emoji from ")),
                    Run::new("\u{25c6} ").emoji(icon),
                    Run::new(set.info.title.clone()).link(link, move |_, cx| {
                        let _ = view.update(cx, |this, cx| {
                            if let Some(set) = target.clone() {
                                this.open_emoji_set_box(set);
                            }
                            cx.notify();
                        });
                    }),
                    Run::new(" as their current status."),
                ]
            }
            (Some(_), None) => vec![Run::new(format!(
                "{name} set this emoji as their current status."
            ))],
        };
        let title: Vec<Run> = title.into_iter().map(Run::bold).collect();
        let subtitle = match about.status {
            Some(_) => "Emoji status is a premium feature.",
            None => {
                "Owners of Telegram Premium accounts have exclusive access to multiple additional features."
            }
        };
        let side = lg(STICKER);
        let device = (side * scale::get()).round() as u32;
        let stars = [p.premium_button_bg1, p.premium_button_bg3].map(c);
        let color: gpui::Hsla = c(self.badge_colors(false).status).into();
        let picture = match about.status {
            Some(id) => canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    crate::custom_emoji::paint(id, bounds.origin, device, color, window);
                },
            )
            .size(gpui::px(side))
            .into_any_element(),
            None => {
                let colors = [(0., p.premium_button_bg1), (1., p.premium_button_bg3)];
                crate::icons::premium_star(&colors, STICKER * 0.9, window).into_any_element()
            }
        };
        let close = self.icon_button(
            "status-box-close",
            Icon::BoxButtonClose,
            (48., 48.),
            None,
            ((4., 4.), 40.),
            (p.box_title_close_fg, p.box_title_close_fg_over),
            window,
            cx,
            |this, _, cx| {
                this.layers.hide_all();
                cx.notify();
            },
        );
        // Over a profile in the layer it goes back to it.
        let back = self.layers.special().is_some().then(|| {
            self.icon_button(
                "status-box-back",
                Icon::Back,
                (48., 48.),
                None,
                ((4., 4.), 40.),
                (p.box_title_close_fg, p.box_title_close_fg_over),
                window,
                cx,
                |this, _, cx| {
                    this.layers.hide_layer();
                    cx.notify();
                },
            )
        });
        let premium = self.have_premium(cx);
        let title_lines = Lines {
            size: 15.,
            height: 21.,
            room: width - 2. * lg(28.),
            centered: true,
            similar: true,
        };
        let about_lines = Lines {
            size: 13.,
            height: 18.,
            similar: true,
            ..title_lines
        };
        frame
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(TOP + STICKER + 12.))
                    .child(
                        super::premium_fx::cocoon_stars(lg(9.), (stars[0], stars[1]))
                            .absolute()
                            .left(gpui::px((width - side * 1.7) / 2.))
                            .top(px(TOP - 6.))
                            .w(gpui::px(side * 1.7))
                            .h(px(STICKER + 6.)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .w_full()
                            .top(px(TOP))
                            .flex()
                            .justify_center()
                            .child(picture),
                    )
                    .children(back.map(|b| div().absolute().top_0().left_0().child(b)))
                    .child(div().absolute().top_0().right_0().child(close)),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        words::text("status-title", &title, title_lines, window)
                            .text_color(c(p.window_bold_fg)),
                    )
                    .child(
                        words::text("status-about", &[Run::new(subtitle)], about_lines, window)
                            .mt(px(10.))
                            .mb(px(if premium { 26. } else { 14. }))
                            .text_color(c(p.window_sub_text_fg)),
                    ),
            )
            .when(!premium, |d| d.child(self.unlock_status(width, window, cx)))
            .into_any_element()
    }

    /// "Unlock Emoji Status" with the Premium gradient.
    fn unlock_status(&self, width: f32, window: &Window, cx: &mut Context<Self>) -> Div {
        const HEIGHT: f32 = 42.;
        const SIDE: f32 = 22.;
        let p = self.palette();
        let w = width - 2. * lg(SIDE);
        let k = window.scale_factor();
        let image = crate::icons::gradient_image(
            (w * k).round() as u32,
            (lg(HEIGHT) * k).round() as u32,
            (0., 0.5),
            (1., 0.5),
            &self.button_stops(),
        );
        let font = scale::font(13.);
        div().w_full().flex().justify_center().mb(px(SIDE)).child(
            div()
                .id("status-unlock")
                .relative()
                .w(gpui::px(w))
                .h(px(HEIGHT))
                .cursor_pointer()
                .child(
                    img(image)
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .object_fit(gpui::ObjectFit::Fill)
                        .rounded(px(RADIUS)),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(p.premium_button_fg))
                        .child("Unlock Emoji Status"),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.show_premium();
                    cx.notify();
                })),
        )
    }

    /// Where the status after `name` stands and how wide it is, `room` for both.
    pub(super) fn status_after(
        &self,
        name: &str,
        font_size: f32,
        room: f32,
        badge: PeerBadge,
        window: &Window,
    ) -> Option<(f32, f32)> {
        if matches!(badge, PeerBadge::None | PeerBadge::Verified) {
            return None;
        }
        let own = text_width_emoji(window, name, font_size, FontWeight::SEMIBOLD).ceil() + 1.;
        let w = self.badge_width(badge, window);
        Some((own.min((room - w).max(0.)), w))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_come_once() {
        let lists = StatusLists {
            colored: vec![1, 2],
            recent: vec![2, 3],
            defaults: vec![3, 4],
            collectibles: Vec::new(),
        };
        let ids = |current| first_section(&lists, current);
        assert_eq!(ids(None), [None, Some(1), Some(2), Some(3), Some(4)]);
        assert_eq!(ids(Some(3)), ids(None));
        assert_eq!(ids(Some(9)).last(), Some(&Some(9)));
    }
}
