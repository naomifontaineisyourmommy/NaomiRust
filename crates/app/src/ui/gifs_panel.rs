//! The panel's "GIFs" tab (`ChatHelpers::GifsListWidget`): the saved GIFs, or what the
//! GIF bot finds, in a mosaic of rows that play; the footer finds GIFs by an emoji.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, Bounds, Context, Corners, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Point, ScrollHandle, StatefulInteractiveElement, Styled, Window, canvas,
    div, point, prelude::FluentBuilder, px as gpx,
};
use tdr_data::emoji_sets::EmojiGroup;
use tdr_data::media::DocRef;
use tdr_data::stickers::Known;

use super::emoji_panel::{
    FOOTER, ICON_AREA, ICON_SKIP, ICON_WIDTH, PAN_RADIUS, SEARCH_HEIGHT, SEARCH_MARGIN,
};
use super::panel_search::{PanelSearch, PanelTab};
use super::panel_send::PanelItem;
use super::stickers_panel::{SEARCH_DELAY, paint_icon};
use super::{MainView, c};
use crate::bridge::Command;
use crate::bridge::stickers::Request;
use crate::icons::{Icon, icon, tinted_image};
use crate::scale::{self, lg, px};

// chat_helpers.style: gifsPadding, inlineMediaHeight, inlineResultsSkip,
// inlineResultsMinWidth, `kInlineItemsMaxPerRow`.
const PADDING: [f32; 4] = [1., 5., 3., 9.];
const ROW: f32 = 96.;
const SKIP: f32 = 3.;
const MIN_WIDTH: f32 = 48.;
const MAX_PER_ROW: usize = 5;
/// `emojiPanWidth - inlineResultsLeft`.
const BIG_WIDTH: f32 = 345. - 11.;

struct Found {
    query: String,
    query_id: i64,
    gifs: Vec<(String, Arc<DocRef>)>,
    next: Option<String>,
    loading: bool,
}

pub(super) struct GifsPanel {
    pub(super) search: PanelSearch,
    /// The search's groups (the emoji's).
    pub(super) groups: Vec<EmojiGroup>,
    pub(super) scroll: ScrollHandle,
    pub(super) asked: bool,
    came: bool,
    saved: Vec<Arc<DocRef>>,
    found: Option<Found>,
    /// The footer's emoji (`gif_search_emojies`) and the chosen one.
    sections: Vec<u16>,
    chosen: Option<usize>,
    /// The GIF under the mouse, over its cross.
    over: Option<(usize, bool)>,
    pressed: Option<(usize, bool)>,
    generation: u64,
    /// Where each was drawn.
    bounds: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    footer_scroll: Rc<Cell<f32>>,
}

/// `MosaicLayout`: where each GIF stands (x, y, width; `ROW` high) and the height.
fn mosaic(sizes: &[(i32, i32)], width: f32) -> (Vec<(f32, f32, f32)>, f32) {
    let natural = |&(w, h): &(i32, i32)| {
        let (w, h) = (w.max(1) as f32, h.max(1) as f32);
        (w * lg(ROW) / h).round().max(lg(MIN_WIDTH))
    };
    let widths: Vec<f32> = sizes.iter().map(natural).collect();
    let available = width - lg(PADDING[0]) - lg(PADDING[2]);
    let mut out = Vec::with_capacity(sizes.len());
    let (mut from, mut y) = (0, 0.);
    while from < widths.len() {
        let (mut to, mut sum) = (from, 0.);
        while to < widths.len() && to - from < MAX_PER_ROW && sum < lg(BIG_WIDTH) {
            sum += widths[to];
            to += 1;
        }
        let row = &widths[from..to];
        let whole = row.len() == MAX_PER_ROW || sum >= lg(BIG_WIDTH);
        let mut real = row.to_vec();
        if whole {
            // The narrow ones first: what their least width takes, the others give.
            let mut order: Vec<usize> = (0..row.len()).collect();
            order.sort_by(|a, b| row[*a].total_cmp(&row[*b]));
            let mut left = available - lg(SKIP) * (row.len() - 1) as f32;
            let mut desired = sum;
            for k in order {
                real[k] = (row[k] * left / desired)
                    .floor()
                    .max(lg(MIN_WIDTH))
                    .min(left);
                left -= real[k];
                desired -= row[k];
            }
        }
        let mut x = lg(PADDING[0]);
        for w in real {
            out.push((x, y, w));
            x += w + lg(SKIP);
        }
        y += lg(ROW) + lg(SKIP);
        from = to;
    }
    (out, y)
}

impl GifsPanel {
    pub(super) fn new() -> Self {
        Self {
            search: PanelSearch::default(),
            groups: Vec::new(),
            scroll: ScrollHandle::new(),
            asked: false,
            came: false,
            saved: Vec::new(),
            found: None,
            sections: Vec::new(),
            chosen: None,
            over: None,
            pressed: None,
            generation: 0,
            bounds: Rc::default(),
            footer_scroll: Rc::default(),
        }
    }

    pub(super) fn set_sections(&mut self, emoji: &[String]) {
        self.sections = (emoji.iter())
            .filter_map(|e| Some(tdr_emoji::find(e)?.0))
            .collect();
    }

    pub(super) fn set_saved(&mut self, gifs: Vec<Arc<DocRef>>) {
        self.came = true;
        self.saved = gifs;
    }

    pub(super) fn is_saved(&self, id: i64) -> bool {
        self.saved.iter().any(|d| d.id == id)
    }

    /// Sent or saved: the first of the saved ones (`addSavedGif`).
    pub(super) fn sent(&mut self, doc: &Arc<DocRef>) {
        self.saved.retain(|d| d.id != doc.id);
        self.saved.insert(0, doc.clone());
    }

    pub(super) fn forget(&mut self, id: i64) {
        self.saved.retain(|d| d.id != id);
        self.over = None;
    }

    pub(super) fn found_came(
        &mut self,
        query: String,
        offset: &str,
        query_id: i64,
        gifs: Vec<(String, Arc<DocRef>)>,
        next: Option<String>,
    ) {
        let Some(f) = (self.found.as_mut()).filter(|f| f.query == query) else {
            return;
        };
        if offset.is_empty() {
            f.gifs.clear();
        }
        f.query_id = query_id;
        f.next = next.filter(|n| !n.is_empty() && !gifs.is_empty());
        f.gifs.extend(gifs);
        f.loading = false;
    }

    fn item(&self, k: usize) -> Option<PanelItem> {
        match &self.found {
            Some(f) => f.gifs.get(k).map(|(id, doc)| PanelItem::Found {
                query_id: f.query_id,
                id: id.clone(),
                doc: doc.clone(),
            }),
            None => self.saved.get(k).cloned().map(PanelItem::Gif),
        }
    }

    fn docs(&self) -> Vec<Arc<DocRef>> {
        match &self.found {
            Some(f) => f.gifs.iter().map(|(_, d)| d.clone()).collect(),
            None => self.saved.clone(),
        }
    }

    /// The mouse left the list.
    pub(super) fn left(&mut self) -> bool {
        self.over.take().is_some()
    }
}

impl MainView {
    fn ensure_gifs(&mut self) {
        if !std::mem::replace(&mut self.gifs.asked, true) {
            let _ = self.commands.send(Command::Stickers(Request::LoadGifs));
            let _ = self.commands.send(Command::Stickers(Request::Limits));
        }
        if self.gifs.sections.is_empty() {
            let limits = self.stickers.limits.gif_emoji.clone();
            self.gifs.set_sections(&limits);
        }
        self.ensure_effects();
    }

    /// The typed text is searched for after a pause; the footer's emoji is left.
    pub(super) fn gif_query_changed(&mut self, query: &str, cx: &mut Context<Self>) {
        self.gifs.generation += 1;
        self.gifs.chosen = None;
        let query = query.trim().to_string();
        if query.is_empty() {
            self.gif_group_left();
            return;
        }
        let generation = self.gifs.generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SEARCH_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                if this.gifs.generation == generation {
                    this.find_gifs(query);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn find_gifs(&mut self, query: String) {
        let Some(peer) = self.selected else { return };
        self.gifs.generation += 1;
        self.gifs.over = None;
        self.gifs.scroll.set_offset(Point::default());
        self.gifs.found = Some(Found {
            query: query.clone(),
            query_id: 0,
            gifs: Vec::new(),
            next: None,
            loading: true,
        });
        let _ = self.commands.send(Command::Stickers(Request::SearchGifs {
            peer,
            query,
            offset: String::new(),
        }));
    }

    pub(super) fn choose_gif_group(&mut self, group: &EmojiGroup, _: &mut Context<Self>) {
        self.gifs.chosen = None;
        self.find_gifs(group.emoticons.concat());
    }

    pub(super) fn gif_group_left(&mut self) {
        self.gifs.found = None;
        self.gifs.over = None;
        self.gifs.scroll.set_offset(Point::default());
    }

    /// The next page when its end is within a screen.
    fn more_gifs(&mut self, height: f32, scroll_h: f32) {
        let bottom = -f32::from(self.gifs.scroll.offset().y) + scroll_h;
        if bottom + scroll_h < height {
            return;
        }
        let Some(peer) = self.selected else { return };
        if let Some(f) = &mut self.gifs.found
            && !f.loading
            && let Some(offset) = f.next.take()
        {
            f.loading = true;
            let query = f.query.clone();
            let _ = self.commands.send(Command::Stickers(Request::SearchGifs {
                peer,
                query,
                offset,
            }));
        }
    }

    pub(super) fn render_gifs_list(
        &mut self,
        width: f32,
        scroll_h: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.ensure_gifs();
        if self.gifs.groups.is_empty() {
            // The Premium group is the emoji's own.
            let groups = self.emoji_panel.groups.iter();
            self.gifs.groups = groups.filter(|g| !g.premium).cloned().collect();
        }
        let p = self.palette();
        let docs = self.gifs.docs();
        let sizes: Vec<(i32, i32)> = docs.iter().map(|d| (d.w, d.h)).collect();
        let (places, rows_h) = mosaic(&sizes, width);
        let top = lg(SEARCH_MARGIN[1]) + lg(SEARCH_HEIGHT) + lg(SEARCH_MARGIN[3]) + lg(PADDING[1]);
        let height = (top + rows_h + lg(PADDING[3])).max(scroll_h);
        self.more_gifs(height, scroll_h);
        let seen_top = -f32::from(self.gifs.scroll.offset().y);
        let scale_factor = window.scale_factor();
        let delete_bg = tinted_image(Icon::EmojiDeleteBg, p.sticker_pan_delete_bg, scale_factor);
        let delete_fg = tinted_image(Icon::EmojiDelete, p.sticker_pan_delete_fg, scale_factor);
        let cross = delete_bg.as_ref().map_or(0., |i| i.1);
        self.gifs
            .bounds
            .borrow_mut()
            .resize(docs.len(), Bounds::default());
        // Files of the lists are not a message's.
        self.media_ui.set_origin(None);
        let mut cells = Vec::new();
        for (k, (doc, &(x, y, w))) in docs.iter().zip(&places).enumerate() {
            let y = top + y;
            if y + lg(ROW) < seen_top || y > seen_top + scroll_h {
                continue;
            }
            let size = (w, lg(ROW));
            let picture = self.gif_preview_cell(doc, size).unwrap_or_else(|| {
                let stripped =
                    (doc.stripped.clone()).map(|b| (format!("stripped:doc:{}", doc.id), b));
                self.cover_canvas(
                    doc.thumb().map(|t| doc.thumb_file(t)),
                    stripped,
                    p.window_bg_over,
                    Corners::default(),
                    false,
                    None,
                )
            });
            let over = self.gifs.over.filter(|o| o.0 == k);
            let saved = self.gifs.found.is_none();
            let delete = over.filter(|_| saved).map(|(_, delete)| {
                let (bg, fg) = (delete_bg.clone(), delete_fg.clone());
                canvas(
                    |_, _, _| {},
                    move |b, _, window, _| {
                        let (o_bg, o_fg) = if delete { (0.5, 1.) } else { (0.3, 0.8) };
                        window.with_element_opacity(Some(o_bg), |window| {
                            paint_icon(&bg, b.origin.x, b.origin.y, window);
                        });
                        window.with_element_opacity(Some(o_fg), |window| {
                            paint_icon(&fg, b.origin.x, b.origin.y, window);
                        });
                    },
                )
                .absolute()
                .top_0()
                .left(gpx(w - cross))
                .size(gpx(cross))
            });
            let all = self.gifs.bounds.clone();
            let on_cross = move |at: Point<Pixels>, b: Bounds<Pixels>| {
                saved && at.x >= b.right() - gpx(cross) && at.y < b.top() + gpx(cross)
            };
            let hit = {
                let all = all.clone();
                move |at: Point<Pixels>| {
                    let b = all.borrow().get(k).copied().unwrap_or_default();
                    (k, on_cross(at, b))
                }
            };
            let (hit_move, hit_down) = (hit.clone(), hit);
            cells.push(
                div()
                    .id(("gif-cell", k))
                    .absolute()
                    .left(gpx(x))
                    .top(gpx(y))
                    .w(gpx(w))
                    .h(gpx(lg(ROW)))
                    .overflow_hidden()
                    .cursor_pointer()
                    .child(
                        canvas(
                            move |b, _, _| {
                                if let Some(own) = all.borrow_mut().get_mut(k) {
                                    *own = b;
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .child(div().absolute().top_0().left_0().size_full().child(picture))
                    .children(delete)
                    .on_mouse_move(cx.listener(move |this, e: &gpui::MouseMoveEvent, _, cx| {
                        let over = Some(hit_move(e.position));
                        if this.gifs.over != over {
                            this.gifs.over = over;
                            cx.notify();
                        }
                    }))
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if !*hovered && this.gifs.over.is_some_and(|o| o.0 == k) {
                            this.gifs.over = None;
                            cx.notify();
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &gpui::MouseDownEvent, _, _| {
                            this.gifs.pressed = Some(hit_down(e.position));
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| this.gif_clicked(k, window, cx)),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                            if let Some(item) = this.gifs.item(k) {
                                let cell = this.gifs.bounds.borrow().get(k).copied();
                                this.open_panel_menu(item, false, cell, e.position, cx);
                                cx.notify();
                            }
                        }),
                    ),
            );
        }
        // `paintInlineItems` of nothing.
        let empty = match &self.gifs.found {
            _ if !docs.is_empty() => None,
            None if self.gifs.came => Some("You have no saved GIFs yet."),
            Some(f) if !f.loading => Some("No results."),
            _ => None,
        };
        let empty = empty.map(|text| {
            let f = scale::font(13.);
            div()
                .absolute()
                .left_0()
                .top_0()
                .w(gpx(width))
                .h(gpx((height / 3.).floor() * 2. + f.height))
                .flex()
                .items_center()
                .justify_center()
                .text_size(f.size)
                .line_height(f.line_height())
                .text_color(c(p.window_sub_text_fg))
                .child(text)
        });
        let search = self.render_panel_search(PanelTab::Gifs, width, window, cx);
        div()
            .id("gifs-list")
            .relative()
            .w(gpx(width))
            .h(gpx(height))
            .children(empty)
            .children(cells)
            .children(search)
            .into_any_element()
    }

    fn gif_clicked(&mut self, k: usize, window: &mut Window, cx: &mut Context<Self>) {
        let pressed = self.gifs.pressed.take();
        if pressed.is_none() || pressed != self.gifs.over {
            return;
        }
        let Some(item) = self.gifs.item(k) else {
            return;
        };
        match (item, pressed) {
            (PanelItem::Gif(doc), Some((_, true))) => {
                self.gifs.forget(doc.id);
                self.ask_save_gif(Known::gif(&doc), true);
            }
            (item, _) => {
                self.flight_from = self.gifs.bounds.borrow().get(k).copied();
                self.send_panel_item(item, Default::default(), window, cx);
            }
        }
        cx.notify();
    }

    /// The footer: the clock (the saved ones), then an emoji for each kind of GIFs.
    pub(super) fn render_gifs_footer(
        &mut self,
        w: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let left = lg(ICON_SKIP);
        let n = self.gifs.sections.len() + 1;
        // Few icons share the whole width (`refreshIconsGeometry`).
        let single = ((w - 2. * left) / n as f32).floor().max(lg(ICON_WIDTH));
        let max_scroll = (n as f32 * single + 2. * left - w).max(0.);
        let scroll = self.gifs.footer_scroll.get().clamp(0., max_scroll);
        self.gifs.footer_scroll.set(scroll);
        let footer_h = lg(FOOTER);
        let area = lg(ICON_AREA);
        let selected = match (&self.gifs.found, self.gifs.chosen) {
            (None, _) => Some(0),
            (Some(_), chosen) => chosen.map(|k| k + 1),
        };
        let side = crate::emoji::size_large();
        let mut row = div()
            .id("gifs-footer")
            .relative()
            .w(gpx(w))
            .h(gpx(footer_h))
            .overflow_hidden();
        for k in 0..n {
            let x = left + k as f32 * single - scroll;
            let active = selected == Some(k);
            let glyph = match k.checked_sub(1).and_then(|k| self.gifs.sections.get(k)) {
                None => icon(
                    Icon::EmojiRecent,
                    if active {
                        p.emoji_sub_icon_fg_active
                    } else {
                        p.emoji_icon_fg
                    },
                    window,
                )
                .into_any_element(),
                Some(&emoji) => {
                    let animated = self.animated_emoji_doc(emoji);
                    canvas(
                        |_, _, _| {},
                        move |b, _, window, _| {
                            let s = side as f32 / scale::get();
                            let at = point(
                                b.origin.x + (b.size.width - gpx(s)) / 2.,
                                b.origin.y + (b.size.height - gpx(s)) / 2.,
                            );
                            let none = gpui::Hsla::default();
                            let drawn = animated.is_some_and(|id| {
                                crate::custom_emoji::paint(id, at, side, none, window)
                            });
                            if !drawn {
                                crate::emoji::paint(emoji, at, side, window);
                            }
                        },
                    )
                    .size_full()
                    .into_any_element()
                }
            };
            row = row.child(
                div()
                    .id(("gifs-footer-icon", k))
                    .absolute()
                    .left(gpx(x))
                    .top_0()
                    .w(gpx(single))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .when(active, |d| {
                        d.child(
                            div()
                                .absolute()
                                .left(gpx(((single - area) / 2.).floor()))
                                .top(gpx(((footer_h - area) / 2.).floor()))
                                .size(gpx(area))
                                .rounded(px(PAN_RADIUS))
                                .bg(c(p.window_bg_ripple)),
                        )
                    })
                    .child(glyph)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.reset_panel_search(PanelTab::Gifs, cx);
                        match k.checked_sub(1) {
                            Some(at) => {
                                this.gifs.chosen = Some(at);
                                let text = (this.gifs.sections.get(at))
                                    .and_then(|e| tdr_emoji::get(*e))
                                    .map(|e| e.text());
                                if let Some(text) = text {
                                    this.find_gifs(text);
                                }
                            }
                            None => {
                                this.gifs.chosen = None;
                                this.gif_group_left();
                            }
                        }
                        cx.notify();
                    })),
            );
        }
        row.on_scroll_wheel(
            cx.listener(move |this, e: &gpui::ScrollWheelEvent, window, cx| {
                let d = e.delta.pixel_delta(window.line_height());
                let delta = if d.x.abs() > d.y.abs() { d.x } else { d.y };
                let to = this.gifs.footer_scroll.get() - f32::from(delta);
                this.gifs.footer_scroll.set(to.clamp(0., max_scroll));
                cx.notify();
            }),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_fill_the_width() {
        let sizes = [(480, 270), (320, 320), (270, 480), (480, 360), (600, 250)];
        let width = 330.;
        let (places, height) = mosaic(&sizes, width);
        assert_eq!(places.len(), sizes.len());
        // 171 + 96 + 54 < 334, with 128 it is wide enough.
        assert!(places[..4].iter().all(|p| p.1 == 0.));
        let last = places[3];
        let right = width - lg(PADDING[2]);
        assert!((last.0 + last.2 - right).abs() <= 1.01, "{last:?}");
        // The last row keeps its own width.
        assert_eq!(places[4].1, lg(ROW) + lg(SKIP));
        assert_eq!(places[4].2, (600. * lg(ROW) / 250.).round());
        assert_eq!(height, 2. * (lg(ROW) + lg(SKIP)));
    }

    #[test]
    fn narrow_ones_keep_the_least_width() {
        let (places, _) = mosaic(&[(20, 400), (1000, 250)], 330.);
        assert_eq!(places[0].2, lg(MIN_WIDTH));
        assert!(places[1].2 > 200.);
    }
}
