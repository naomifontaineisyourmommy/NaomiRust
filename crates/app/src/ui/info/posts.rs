//! "Posted Stories" of a profile (`Info::Stories`): a grid of tall pictures. The
//! stories themselves can't be opened yet.

use std::cell::Cell;
use std::time::Instant;

use gpui::{AnyElement, Context, FontWeight};
use gpui::{
    Corners, Div, InteractiveElement, IntoElement, MouseButton, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};
use tdr_data::gifts::Post;
use tdr_data::media::MediaView;
use tdr_data::tdr_storage::PeerKey;

use super::{InfoPage, ListAct, Place};
use crate::bridge::profile::Request;
use crate::icons::{Icon, icon};
use crate::popup_menu::{Entry as MenuEntry, MenuAction, PopupMenu};
use crate::scale::{self, lg, px};
use crate::ui::media::format_duration;
use crate::ui::{FONT_SIZE, MainView, c, service_pill, text_width};

/// `kStoryRatio`: a cell's height by its width.
const RATIO: f32 = 1.46;
/// `infoMediaMinGridSize`, `infoMediaSkip`, `infoMediaLeft`.
const MIN_CELL: f32 = 82.;
const SKIP: f32 = 2.;
const LEFT: f32 = 3.;
const FONT: f32 = 13.;
const PILL: f32 = 5.;
const PILL_RADIUS: f32 = 10.;

#[derive(Default)]
pub(super) struct PostList {
    pub(super) list: Vec<Post>,
    pub(super) total: i32,
    pub(super) next: bool,
    pub(super) loading: bool,
    /// Where the page was, since when it stands, since when the date is there.
    pub(super) moved: Cell<Option<(f32, Instant, Option<Instant>)>>,
}

/// `kScrollDateHideTimeout`, the date's animation.
const DATE_STAYS: f32 = 1000.;
const DATE_MS: f32 = 200.;
pub(super) const DATE_TOP: f32 = 8.;

/// How many cells stand in a row and how wide they are.
fn columns(width: f32) -> (usize, f32) {
    let skip = lg(SKIP);
    let room = width - 2. * lg(LEFT) + skip;
    let count = ((room / (lg(MIN_CELL) + skip)).floor() as usize).max(1);
    let side = (room / count as f32).floor() - skip;
    (count, side)
}

impl MainView {
    pub(super) fn ask_posts(&mut self, peer: PeerKey, more: bool) {
        let posts = self.info.posts.entry(peer).or_default();
        if posts.loading {
            return;
        }
        posts.loading = true;
        self.send_profile(Request::Posts { peer, more });
    }

    pub(super) fn posts_page(
        &self,
        place: Place,
        peer: PeerKey,
        width: f32,
        (offset, view): (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(posts) = self.info.posts.get(&peer) else {
            return div().h(gpui::px(view));
        };
        if posts.list.is_empty() {
            return div().h(gpui::px(view));
        }
        let (count, side) = columns(width);
        let skip = lg(SKIP);
        let step = (side * RATIO).floor() + skip;
        let rows = posts.list.len().div_ceil(count);
        // Only what is on the screen.
        let from = ((offset / step).floor().max(1.) as usize - 1) * count;
        let till = ((((offset + view) / step).ceil() as usize + 1) * count).min(posts.list.len());
        let left = ((width - (side + skip) * count as f32 + skip) / 2.).floor();
        div()
            .relative()
            .w(gpui::px(width))
            .h(gpui::px((rows as f32 * step).max(view)))
            .children((from.min(till)..till).map(|i| {
                let at = (
                    left + (i % count) as f32 * (side + skip),
                    (i / count) as f32 * step,
                );
                self.post_cell(place, &posts.list[i], at, (side, step - skip), window, cx)
            }))
    }

    /// The day of the stories at the top, over them while the page moves
    /// (`ListWidget`'s floating date).
    pub(super) fn posts_date(
        &self,
        peer: PeerKey,
        width: f32,
        offset: f32,
        window: &Window,
    ) -> Option<Div> {
        let posts = self.info.posts.get(&peer)?;
        let now = Instant::now();
        let ms = |t: Instant| (now - t).as_secs_f32() * 1000.;
        let (at, stood, shown) = posts.moved.get().unwrap_or((offset, now, None));
        let gone = |stood: Instant| ms(stood) >= DATE_STAYS + DATE_MS;
        let (stood, shown) = if (at - offset).abs() > 0.5 {
            let shown = shown.filter(|_| !gone(stood)).unwrap_or(now);
            (now, Some(shown))
        } else {
            (stood, shown.filter(|_| !gone(stood)))
        };
        posts.moved.set(Some((offset, stood, shown)));
        let appear = (ms(shown?) / DATE_MS).min(1.);
        let leave = ((ms(stood) - DATE_STAYS) / DATE_MS).clamp(0., 1.);
        crate::repaint::after_ms(16);
        let (count, side) = columns(width);
        let step = (side * RATIO).floor() + lg(SKIP);
        let first = (offset.max(0.) / step).floor() as usize * count;
        let day = crate::present::day_of(posts.list.get(first)?.date)?;
        let text = crate::present::day_divider(day, chrono::Local::now().date_naive());
        let w = text_width(window, &text, FONT_SIZE, FontWeight::SEMIBOLD).ceil() + 1.;
        let font = scale::font(FONT_SIZE);
        Some(
            div()
                .absolute()
                .left_0()
                .w_full()
                .flex()
                .justify_center()
                .text_size(font.size)
                .line_height(font.line_height())
                .opacity(appear * (1. - leave))
                .child(service_pill(self.palette(), text, w)),
        )
    }

    fn post_cell(
        &self,
        place: Place,
        post: &Post,
        (x, y): (f32, f32),
        (w, h): (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        // A story's file can't be asked for again through a message.
        self.media_ui.set_origin(None);
        let need = (w.max(h) * scale::get()).ceil() as i32;
        let (loc, stripped, duration) = match &post.media {
            MediaView::Photo { photo, .. } => (
                (photo.sizes.iter())
                    .filter(|s| !s.kind.is_empty() && s.w.max(s.h) >= need)
                    .min_by_key(|s| i64::from(s.w) * i64::from(s.h))
                    .or_else(|| photo.large())
                    .map(|s| photo.file(s)),
                (photo.stripped.clone()).map(|b| (format!("stripped:photo:{}", photo.id), b)),
                None,
            ),
            MediaView::Document { doc, .. } => (
                doc.thumb().map(|t| doc.thumb_file(t)),
                (doc.stripped.clone()).map(|b| (format!("stripped:doc:{}", doc.id), b)),
                Some(doc.duration.floor() as i64),
            ),
            _ => (None, None, None),
        };
        let picture = self.cover_canvas(
            loc,
            stripped,
            p.window_bg_over,
            Corners::default(),
            false,
            None,
        );
        let font = scale::font(FONT);
        let id: SharedString = format!("post-{}-{}", place == Place::Side, post.id).into();
        div()
            .id(id)
            .absolute()
            .left(gpui::px(x))
            .top(gpui::px(y))
            .w(gpui::px(w))
            .h(gpui::px(h))
            .overflow_hidden()
            .cursor_pointer()
            .child(picture)
            .when_some(duration, |d, duration| {
                d.child(
                    div()
                        .absolute()
                        .left(px(PILL))
                        .bottom(px(PILL))
                        .px(px(PILL))
                        .rounded(px(PILL_RADIUS))
                        .bg(c(p.msg_date_img_bg))
                        .flex()
                        .items_center()
                        .gap(px(PILL))
                        .text_size(font.size)
                        .line_height(font.line_height())
                        .text_color(c(p.msg_date_img_fg))
                        .child(icon(
                            Icon::OverviewVideoPlay,
                            p.history_file_thumb_icon_fg,
                            window,
                        ))
                        .child(format_duration(duration)),
                )
            })
            .when(post.pinned, |d| {
                d.child(div().absolute().right(px(PILL)).top(px(PILL)).child(icon(
                    Icon::DialogsPinned,
                    p.history_file_thumb_icon_fg,
                    window,
                )))
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.show_toast("Viewing stories is not available yet.", None);
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                    let act = || MenuAction::InfoList(place, ListAct::Stub);
                    let entries = vec![
                        MenuEntry::action("View Anonymously", Icon::MenuStealthLocked, act()),
                        MenuEntry::action("Report", Icon::MenuReport, act()),
                    ];
                    this.open_popup(PopupMenu::new(entries, true, e.position));
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    /// "N posts", the first of the shared media (`AddStoriesButton`).
    pub(super) fn posts_total(&self, peer: PeerKey) -> i32 {
        self.info.posts.get(&peer).map_or(0, |p| p.total)
    }

    pub(super) fn open_posts(&mut self, place: Place, peer: PeerKey, cx: &mut Context<Self>) {
        self.push_page(place, InfoPage::Posts(peer), cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_in_the_layer() {
        assert_eq!(columns(lg(392.)).0, 4);
        assert_eq!(columns(10.).0, 1);
    }
}
