//! The search field over the lists of the emoji panel's tabs (`Ui::TabbedSearch`,
//! `SearchWithGroups`): a pill with the groups' strip at its right; each tab has its own.

use gpui::{
    AnyElement, AppContext, Bounds, Context, Corners, Entity, Focusable, FontWeight,
    InteractiveElement, IntoElement, MouseButton, ParentElement, StatefulInteractiveElement,
    Styled, Window, canvas, div, point, prelude::FluentBuilder,
};
use tdr_data::emoji_sets::EmojiGroup;

use super::emoji_panel::{SEARCH_HEIGHT, SEARCH_MARGIN};
use super::{MainView, c};
use crate::bridge::Command;
use crate::icons::{Icon, icon};
use crate::scale::{self, lg, px};
use crate::text_input::TextInput;
use gpui::px as gpx;

/// The panel's tabs (`SelectorTab`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum PanelTab {
    #[default]
    Emoji,
    Stickers,
    Gifs,
}

/// A tab's search field and its groups.
#[derive(Default)]
pub(super) struct PanelSearch {
    pub(super) field: Option<Entity<TextInput>>,
    pub(super) query: String,
    /// The mouse is over the cancel cross.
    cancel_over: bool,
    /// The groups' left edge (`None`: at its start) and the chosen one.
    groups_left: Option<f32>,
    pub(super) chosen: Option<usize>,
}

/// The search's groups strip and the field's place beside it.
struct GroupsStrip {
    element: AnyElement,
    /// The field's left in the pill and its width.
    field_x: f32,
    field_width: f32,
    /// The fade's opacity while the field is pushed under it.
    fade: Option<f32>,
    /// The strip's left edge limits and the pill's width (the wheel's moves).
    range: (f32, f32, f32),
}

/// `fadeLeft`'s width (`fade_horizontal`).
const GROUPS_FADE_WIDTH: f32 = 20.;

/// `defaultTabbedSearch`: `groupWidth`, `groupSkip`, `defaultFieldWidth`, and
/// `kCategoryIconSizeOverride`.
const GROUP_WIDTH: f32 = 30.;
const GROUP_SKIP: f32 = 2.;
const DEFAULT_FIELD_WIDTH: f32 = 103.;
const ICON_OVERRIDE: f32 = 22.;

impl MainView {
    pub(super) fn panel_search(&self, tab: PanelTab) -> &PanelSearch {
        match tab {
            PanelTab::Emoji => &self.emoji_panel.search,
            PanelTab::Stickers => &self.stickers.search,
            PanelTab::Gifs => &self.gifs.search,
        }
    }

    pub(super) fn panel_search_mut(&mut self, tab: PanelTab) -> &mut PanelSearch {
        match tab {
            PanelTab::Emoji => &mut self.emoji_panel.search,
            PanelTab::Stickers => &mut self.stickers.search,
            PanelTab::Gifs => &mut self.gifs.search,
        }
    }

    /// The groups: stickers have their own with Premium ones at the end.
    fn panel_groups(&self, tab: PanelTab) -> &[EmojiGroup] {
        match tab {
            PanelTab::Emoji => &self.emoji_panel.groups,
            PanelTab::Gifs => &self.gifs.groups,
            PanelTab::Stickers => &self.stickers.groups,
        }
    }

    /// The tab's search field, made when the tab is first shown.
    pub(super) fn ensure_panel_search(&mut self, tab: PanelTab, cx: &mut Context<Self>) {
        if self.panel_search(tab).field.is_some() {
            return;
        }
        let palette = self.palette();
        let field = cx.new(|cx| {
            let mut field = TextInput::new("Search", palette, cx);
            field.set_single_line(true);
            field
        });
        cx.observe(&field, move |this, field, cx| {
            let query = field.read(cx).text();
            let search = this.panel_search_mut(tab);
            if query != search.query {
                search.query = query.clone();
                if !query.is_empty() {
                    search.chosen = None;
                    search.groups_left = None;
                }
                match tab {
                    PanelTab::Emoji => this.emoji_query_changed(&query, cx),
                    PanelTab::Stickers => this.sticker_query_changed(&query, cx),
                    PanelTab::Gifs => this.gif_query_changed(&query, cx),
                }
            }
            cx.notify();
        })
        .detach();
        self.panel_search_mut(tab).field = Some(field);
        self.preload_panel_groups();
    }

    /// The search's groups, asked for before the panel is opened.
    pub(super) fn preload_panel_groups(&mut self) {
        if !std::mem::replace(&mut self.emoji_panel.groups_asked, true) {
            let _ = self.commands.send(Command::LoadEmojiGroups);
            let _ = (self.commands).send(Command::Stickers(
                crate::bridge::stickers::Request::LoadGroups,
            ));
        }
    }

    /// Back to the whole list: no text, no group.
    pub(super) fn reset_panel_search(&mut self, tab: PanelTab, cx: &mut Context<Self>) {
        let search = self.panel_search_mut(tab);
        search.groups_left = None;
        if search.chosen.take().is_some() {
            self.panel_group_left(tab);
        }
        if !self.panel_search(tab).query.is_empty()
            && let Some(field) = self.panel_search(tab).field.clone()
        {
            field.update(cx, |f, cx| f.set_text(String::new(), cx));
        }
    }

    fn panel_group_left(&mut self, tab: PanelTab) {
        match tab {
            PanelTab::Emoji => self.emoji_group_left(),
            PanelTab::Stickers => self.sticker_group_left(),
            PanelTab::Gifs => self.gif_group_left(),
        }
    }

    fn panel_group_chosen(&mut self, tab: PanelTab, k: usize, cx: &mut Context<Self>) {
        let Some(group) = self.panel_groups(tab).get(k).cloned() else {
            return;
        };
        self.panel_search_mut(tab).chosen = Some(k);
        match tab {
            PanelTab::Emoji => self.choose_emoji_group(&group, cx),
            PanelTab::Stickers => self.choose_sticker_group(&group, cx),
            PanelTab::Gifs => self.choose_gif_group(&group, cx),
        }
        cx.notify();
    }

    /// `GroupsStrip` at its place in a search pill `pill_w` wide: the groups'
    /// icons (22 px custom emoji) 30 px apart, the chosen one on a circle, the
    /// wheel moving them (`moveGroupsBy`); where the field goes left of them.
    fn render_groups_strip(
        &self,
        tab: PanelTab,
        pill_w: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> GroupsStrip {
        let p = self.palette();
        let groups = self.panel_groups(tab);
        let single = lg(GROUP_WIDTH);
        let skip = lg(GROUP_SKIP);
        let fade_start = lg(33.);
        let count = groups.len();
        let strip_w = count as f32 * single;
        // `clampGroupsLeft`, inside the pill (the search button included).
        let default_left = fade_start + lg(DEFAULT_FIELD_WIDTH);
        let min = pill_w - strip_w;
        let max = default_left.max(min);
        let left = self
            .panel_search(tab)
            .groups_left
            .unwrap_or(pill_w)
            .clamp(min, max);
        let placeholder_w = super::text_width(window, "Search", 13., FontWeight::NORMAL) + lg(4.);
        let field_min = placeholder_w.min(lg(DEFAULT_FIELD_WIDTH));
        let field_width = (left - fade_start).max(field_min);
        let field_left = left - field_width - fade_start;
        let height = px(SEARCH_HEIGHT);
        let side = (lg(ICON_OVERRIDE) * scale::get()).round() as u32;
        let chosen = self.panel_search(tab).chosen;
        let mut strip = div()
            .id("panel-groups")
            .absolute()
            .top_0()
            .left(gpx(left))
            .w(gpx(strip_w))
            .h(height);
        for (k, group) in groups.iter().enumerate() {
            let id = group.icon;
            let active = chosen == Some(k);
            let color: gpui::Hsla = c(if active {
                p.emoji_sub_icon_fg_active
            } else {
                p.emoji_icon_fg
            })
            .into();
            let circle = c(p.window_bg_ripple);
            strip = strip.child(
                div()
                    .id(("panel-group", k))
                    .absolute()
                    .left(gpx(k as f32 * single))
                    .top_0()
                    .w(gpx(single))
                    .h_full()
                    .cursor_pointer()
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                let h = f32::from(bounds.size.height);
                                if active {
                                    let d = single - 2. * skip;
                                    window.paint_quad(
                                        gpui::fill(
                                            Bounds::new(
                                                point(
                                                    bounds.origin.x + gpx(skip),
                                                    bounds.origin.y
                                                        + gpx(((h - single) / 2. + skip).floor()),
                                                ),
                                                gpui::size(gpx(d), gpx(d)),
                                            ),
                                            circle,
                                        )
                                        .corner_radii(Corners::all(gpx(d / 2.))),
                                    );
                                }
                                let s = side as f32 / scale::get();
                                let at = point(
                                    bounds.origin.x + gpx(((single - s) / 2.).floor()),
                                    bounds.origin.y + gpx(((h - s) / 2.).floor()),
                                );
                                crate::custom_emoji::paint(id, at, side, color, window);
                            },
                        )
                        .size_full(),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.panel_group_chosen(tab, k, cx);
                    })),
            );
        }
        // `moveGroupsTo`'s fade over the search button, shown once the field
        // is pushed under it (in the pill's coordinates).
        let field_x = fade_start + field_left;
        let fade = (field_x < fade_start).then(|| {
            if field_x < fade_start / 2. {
                1.
            } else {
                (fade_start - field_x) / (fade_start / 2.)
            }
        });
        GroupsStrip {
            element: strip.into_any_element(),
            field_x,
            field_width,
            fade,
            range: (min, max, pill_w),
        }
    }

    /// The pill at the top of a list `width` wide.
    pub(super) fn render_panel_search(
        &self,
        tab: PanelTab,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.palette();
        let cancel_color = if self.panel_search(tab).cancel_over {
            p.emoji_sub_icon_fg_active
        } else {
            p.emoji_icon_fg
        };
        let chosen_group = self.panel_search(tab).chosen;
        let has_query = !self.panel_search(tab).query.is_empty();
        let groups_strip = (!has_query && !self.panel_groups(tab).is_empty()).then(|| {
            let [ml, _, mr, _] = SEARCH_MARGIN;
            let pill_w = width - lg(ml) - lg(mr);
            self.render_groups_strip(tab, pill_w, window, cx)
        });
        self.panel_search(tab)
            .field
            .clone()
            .map(|field| {
                let [ml, mt, mr, _] = SEARCH_MARGIN;
                let pill_w = width - lg(ml) - lg(mr);
                let pill_bg = c(p.window_bg_over);
                let outer = c(p.emoji_pan_bg);
                let search_button = div()
                    .id("panel-search-icon")
                    .flex_none()
                    .w(px(33.))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(chosen_group.is_some(), |d| d.cursor_pointer())
                    .child(if chosen_group.is_some() {
                        icon(Icon::EmojiBack, p.menu_icon_fg, window)
                    } else {
                        icon(Icon::EmojiSearch, p.emoji_icon_fg, window)
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            // `_back`: out of the group, the strip to its start.
                            if this.panel_search_mut(tab).chosen.take().is_some() {
                                this.panel_search_mut(tab).groups_left = None;
                                this.panel_group_left(tab);
                                window.prevent_default();
                                cx.stop_propagation();
                                cx.notify();
                            }
                        }),
                    );
                let range = groups_strip.as_ref().map(|strip| strip.range);
                let pill = div()
                    .absolute()
                    .left(gpx(lg(ml)))
                    .top(px(mt))
                    .w(gpx(pill_w))
                    .h(px(SEARCH_HEIGHT))
                    .rounded(px(SEARCH_HEIGHT / 2.))
                    .bg(pill_bg)
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .cursor_text()
                    .on_mouse_down(MouseButton::Left, {
                        let field = field.clone();
                        move |_, window, cx| {
                            window.focus(&field.focus_handle(cx));
                            cx.stop_propagation();
                        }
                    })
                    // `SearchWithGroups::wheelEvent`: the wheel over the pill moves
                    // the groups and never reaches the panel.
                    .on_scroll_wheel(cx.listener(
                        move |this, e: &gpui::ScrollWheelEvent, window, cx| {
                            cx.stop_propagation();
                            let Some((min, max, pill_w)) = range else {
                                return;
                            };
                            let d = e.delta.pixel_delta(window.line_height());
                            let delta = if d.x.abs() > d.y.abs() { d.x } else { d.y };
                            let now = this
                                .panel_search(tab)
                                .groups_left
                                .unwrap_or(pill_w)
                                .clamp(min, max);
                            this.panel_search_mut(tab).groups_left =
                                Some((now + f32::from(delta)).clamp(min, max));
                            cx.notify();
                        },
                    ));
                match groups_strip {
                    // Under each other: the groups, the field, the fade, the search
                    // button, the rounded right edge (`initEdges`).
                    Some(strip) => {
                        let mut transparent = pill_bg;
                        transparent.a = 0.;
                        let fade_start = lg(33.);
                        pill.child(strip.element)
                            .child(
                                div()
                                    .id("panel-search-field")
                                    .absolute()
                                    .top_0()
                                    .left(gpx(strip.field_x))
                                    .w(gpx(strip.field_width))
                                    .h_full()
                                    .flex()
                                    .items_center()
                                    .occlude()
                                    .child(field.clone()),
                            )
                            .children(strip.fade.map(|opacity| {
                                div()
                                    .absolute()
                                    .top_0()
                                    .left_0()
                                    .h_full()
                                    .flex()
                                    .opacity(opacity)
                                    .child(div().w(gpx(fade_start)).h_full().bg(pill_bg))
                                    .child(div().w(gpx(lg(GROUPS_FADE_WIDTH))).h_full().bg(
                                        gpui::linear_gradient(
                                            90.,
                                            gpui::linear_color_stop(pill_bg, 0.),
                                            gpui::linear_color_stop(transparent, 1.),
                                        ),
                                    ))
                            }))
                            .child(search_button.absolute().top_0().left_0().occlude())
                            .child(
                                canvas(
                                    |_, _, _| {},
                                    move |bounds, _, window, _| {
                                        let scale = window.scale_factor();
                                        let h =
                                            (f32::from(bounds.size.height) * scale).round() as u32;
                                        let (image, pad) = crate::icons::round_edge_image(outer, h);
                                        let pad = pad as f32 / scale;
                                        let w = (h / 2) as f32 / scale;
                                        let right = bounds.origin.x + bounds.size.width;
                                        let at = Bounds::new(
                                            point(right - gpx(w + pad), bounds.origin.y - gpx(pad)),
                                            gpui::size(
                                                gpx(w + 2. * pad),
                                                bounds.size.height + gpx(2. * pad),
                                            ),
                                        );
                                        let _ = window.paint_image(
                                            at,
                                            Corners::default(),
                                            image,
                                            0,
                                            false,
                                        );
                                    },
                                )
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full(),
                            )
                    }
                    None => pill
                        .child(search_button)
                        .child(div().flex_1().min_w(px(0.)).child(field.clone()))
                        .when(has_query, |d| {
                            // `TabbedSearch`'s cancel: clears the query.
                            let field = field.clone();
                            d.child(
                                div()
                                    .id("panel-search-cancel")
                                    .flex_none()
                                    .size(px(SEARCH_HEIGHT))
                                    .cursor_pointer()
                                    .child(
                                        canvas(
                                            |_, _, _| {},
                                            move |bounds, _, window, _| {
                                                super::chrome::paint_cross(
                                                    bounds,
                                                    cancel_color,
                                                    window,
                                                )
                                            },
                                        )
                                        .size_full(),
                                    )
                                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                                        this.panel_search_mut(tab).cancel_over = *hovered;
                                        cx.notify();
                                    }))
                                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                        window.prevent_default();
                                        cx.stop_propagation();
                                        field.update(cx, |f, cx| f.set_text(String::new(), cx));
                                        window.focus(&field.focus_handle(cx));
                                    }),
                            )
                        }),
                }
            })
            .map(IntoElement::into_any_element)
    }
}
