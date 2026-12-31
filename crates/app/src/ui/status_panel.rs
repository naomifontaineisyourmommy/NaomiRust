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

use super::info::words::{self, Lines, Run};
use super::layers::LayerBox;
use super::{MainView, c, text_width_emoji};
use crate::bridge::{Command, EmojiSet, PeerBadge};
use crate::icons::{Icon, icon};
use crate::popup_menu::{Entry as MenuEntry, MenuAction, PopupMenu};
use crate::scale::{self, lg, px};

/// `emojiPanWidth`, `emojiPanMinHeight`, `emojiPanRadius`.
const WIDTH: f32 = 345.;
const HEIGHT: f32 = 405.;
const MIN_HEIGHT: f32 = 278.;
const RADIUS: f32 = 8.;
const CELL: f32 = 40.;
const COLUMNS: usize = 8;
const HEADER: f32 = 33.;
const SEARCH: f32 = 33.;
const SEARCH_TOP: f32 = 8.;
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
    scroll: ScrollHandle,
    search: Option<Entity<crate::text_input::TextInput>>,
    query: String,
    over: StdCell<Option<usize>>,
    about: Option<StatusBox>,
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

struct Section {
    title: Option<String>,
    cells: Vec<Option<i64>>,
}

/// `EmojiListWidget` in the status mode: no status, then the colored ones, the
/// recent and the usual, each once.
fn first_section(lists: &StatusLists, current: Option<i64>) -> Vec<Option<i64>> {
    let mut seen = HashSet::new();
    let colored = lists.colored.iter().take(COLUMNS - 1);
    let mut list: Vec<i64> = (colored.chain(&lists.recent).chain(&lists.defaults).copied())
        .filter(|id| seen.insert(*id))
        .collect();
    let owned = |id: i64| lists.collectibles.iter().any(|c| c.document() == id);
    if let Some(id) = current.filter(|id| !seen.contains(id) && !owned(*id)) {
        list.insert(0, id);
    }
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
            title: None,
            cells: first,
        }];
        if !lists.collectibles.is_empty() {
            sections.push(Section {
                title: Some("Collectibles".into()),
                cells: (lists.collectibles.iter())
                    .map(|c| Some(c.document()))
                    .collect(),
            });
        }
        let sets = self.emoji_panel.sets.iter().filter(|s| s.installed);
        sections.extend(sets.map(|s| Section {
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
        vec![Section { title: None, cells }]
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
        let w = lg(WIDTH).min(vw - 2. * lg(MARGIN));
        // `EmojiStatusPanel::show`: under the status, a little to its right.
        let badge_w = f32::from(spot.size.width);
        let right = f32::from(spot.left()) + 3. * badge_w;
        let left = (right - w).clamp(lg(MARGIN), (vw - w - lg(MARGIN)).max(lg(MARGIN)));
        let line = f32::from(scale::font(13.).line_height());
        let top = f32::from(spot.bottom()) - (line / 2.).floor() + lg(MARGIN);
        let h = (vh - top - lg(MARGIN)).clamp(lg(MIN_HEIGHT) / 2., lg(HEIGHT));
        let top = top.min(vh - h - lg(MARGIN)).max(lg(MARGIN));
        let grown = crate::anim::ease_out_circ(shown);
        let shown_h = match open.hiding {
            Some(_) => h,
            None => h * (0.4 + 0.6 * grown),
        };

        let sections = self.status_sections(cx);
        let size_cell = ((w - 2. * lg(MARGIN)) / COLUMNS as f32)
            .floor()
            .min(lg(CELL));
        let pad = ((w - size_cell * COLUMNS as f32) / 2.).floor();
        let head = lg(SEARCH_TOP) + lg(SEARCH) + lg(6.);
        let scrolled = -f32::from(self.status.scroll.offset().y);
        let (from, to) = (scrolled - h, scrolled + 2. * h);
        let mut content = div().relative().w(gpui::px(w));
        let mut y = 0.;
        let current = match self.own_status(cx) {
            PeerBadge::Status { id, .. } => Some(id),
            _ => None,
        };
        let status_fg: gpui::Hsla = c(self.badge_colors(false).status).into();
        let mut number = 0;
        for (s, section) in sections.iter().enumerate() {
            if let Some(title) = &section.title {
                if y + lg(HEADER) > from && y < to {
                    content = content.child(
                        div()
                            .absolute()
                            .left(px(14.))
                            .top(gpui::px(y + lg(10.)))
                            .w(gpui::px(w - lg(28.)))
                            .text_size(scale::font(13.).size)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(p.emoji_pan_header_fg))
                            .child(crate::one_line::one_line(title.clone())),
                    );
                }
                y += lg(HEADER);
            }
            for (i, cell) in section.cells.iter().enumerate() {
                number += 1;
                let cell_top = y + (i / COLUMNS) as f32 * size_cell;
                if cell_top + size_cell < from || cell_top > to {
                    continue;
                }
                let cell_left = pad + (i % COLUMNS) as f32 * size_cell;
                content = content.child(self.status_cell(
                    (number, *cell),
                    (cell_left, cell_top, size_cell),
                    s == 0 && *cell == current,
                    status_fg,
                    window,
                    cx,
                ));
            }
            y += section.cells.len().div_ceil(COLUMNS) as f32 * size_cell;
        }
        let content = content.h(gpui::px(y + lg(MARGIN)));
        let search = self.status.search.clone().map(|field| {
            let focus = field.clone();
            div()
                .id("status-search")
                .absolute()
                .left(px(MARGIN))
                .right(px(MARGIN))
                .top(px(SEARCH_TOP))
                .h(px(SEARCH))
                .rounded(px(SEARCH / 2.))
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
                        .size(px(SEARCH))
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
                    .id("status-scroll")
                    .absolute()
                    .left_0()
                    .top(gpui::px(head))
                    .w_full()
                    .h(gpui::px((shown_h - head).max(0.)))
                    .overflow_y_scroll()
                    .track_scroll(&self.status.scroll)
                    .child(content),
            )
            .children(search);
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

    fn status_cell(
        &self,
        (number, cell): (usize, Option<i64>),
        (left, top, side): (f32, f32, f32),
        chosen: bool,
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
            .left(gpui::px(left))
            .top(gpui::px(top))
            .size(gpui::px(side))
            .rounded(px(RADIUS))
            .when(over || chosen, |d| d.bg(c(p.window_bg_over)))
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
            .child(picture)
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
        assert_eq!(ids(Some(9))[..2], [None, Some(9)]);
    }
}
