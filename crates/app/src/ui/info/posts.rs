//! "Posted Stories" of a profile (`Info::Stories`): a grid of tall pictures. The
//! stories themselves can't be opened yet.

use std::cell::Cell;
use std::time::{Duration, Instant};

use gpui::{AnyElement, Context, FontWeight};
use gpui::{
    Corners, Div, InteractiveElement, IntoElement, MouseButton, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, canvas, div, prelude::FluentBuilder,
};
use tdr_data::gifts::{Post, PostsOf};
use tdr_data::media::MediaView;
use tdr_data::tdr_storage::PeerKey;

use super::{Entry, InfoPage, ListAct, MediaKind, Place, words};
use crate::bridge::profile::Request;
use crate::icons::{Icon, icon};
use crate::popup_menu::{Entry as MenuEntry, MenuAction, PopupMenu};
use crate::scale::{self, lg, px};
use crate::ui::media::format_duration;
use crate::ui::{FONT_SIZE, MainView, c, service_pill, text_width};

/// `kStoryRatio`: a cell's height by its width.
const RATIO: f32 = 1.46;
/// `infoMediaSkip`.
const SKIP: f32 = 2.;
const FONT: f32 = 13.;
const PILL: f32 = 5.;
const PILL_RADIUS: f32 = 10.;
/// `infoMediaMargin`, the bottom with what is under a list.
const MARGIN_TOP: f32 = 6.;
const MARGIN_BOTTOM: f32 = 8.;
/// `giftListAbout`, its margin.
const ABOUT_FONT: f32 = 14.;
const ABOUT_SKIP: f32 = 24.;
/// The tab that makes an album.
const ADD_ALBUM: i32 = -1;

#[derive(Default)]
pub(super) struct PostList {
    pub(super) list: Vec<Post>,
    pub(super) total: i32,
    pub(super) next: bool,
    pub(super) loading: bool,
    pub(super) loaded: bool,
    /// Where the page was, since when it stands, since when the date is there.
    pub(super) moved: Cell<Option<(f32, Instant, Option<Instant>)>>,
}

/// `kScrollDateHideTimeout`, the date's animation.
const DATE_STAYS: f32 = 1000.;
const DATE_MS: f32 = 200.;
pub(super) const DATE_TOP: f32 = 8.;

/// How many cells stand in a row, how wide they are, where they begin. They follow the
/// zoom of the grids, but are a step smaller until it is made larger.
fn post_grid(width: f32, zoom: i32) -> (usize, f32, f32) {
    let step = if zoom > 0 { zoom } else { zoom.min(-1) };
    crate::ui::media_list::grid(width, MediaKind::Video, step)
}

fn preview_grid(width: f32, total: usize) -> (usize, f32, f32) {
    let (most, side, left) = post_grid(width, 0);
    let count = most.min(total.clamp(1, 4));
    if count == most {
        return (most, side, left);
    }
    let skip = lg(SKIP);
    let left = lg(crate::ui::media_list::GRID_LEFT);
    let side = ((width - 2. * left + skip) / count as f32).floor() - skip;
    let left = ((width - (side + skip) * count as f32 + skip) / 2.).floor();
    (count, side, left)
}

/// `infoProfileTabsStrip`.
const TABS_HEIGHT: f32 = 62.;
const TAB_HEIGHT: f32 = 36.;
const TAB_SIDE: f32 = 20.;
const TAB_ACTIVE_SKIP: f32 = 4.;

impl PostList {
    fn count(&self) -> usize {
        (self.total.max(0) as usize).max(self.list.len())
    }
}

impl MainView {
    fn post_columns(&self, of: PostsOf, total: usize, width: f32) -> (usize, f32, f32) {
        if of == PostsOf::Previews {
            // `BotPreviewProvider::fillSections`: four at most, fewer are wider.
            return preview_grid(width, total);
        }
        post_grid(width, self.info.zoom())
    }

    /// `Info::Profile::TabsStrip` with the only tab of a bot's pictures.
    pub(super) fn preview_tab(&self, width: f32, window: &Window) -> AnyElement {
        let p = self.palette();
        let font = scale::font(13.);
        let text = "Preview";
        let own = text_width(window, text, 13., FontWeight::SEMIBOLD).ceil() + 1.;
        let (w, h) = (own + 2. * lg(TAB_SIDE), lg(TAB_HEIGHT));
        let light = gpui::Hsla::from(c(p.window_bg)).l >= 0.5;
        let line = 1. / scale::get();
        // `PaintIslandOutline`: brighter at the top, almost gone at the sides.
        let side = |from: f32, to: f32, angle: f32| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .rounded_full()
                .bg(gpui::linear_gradient(
                    angle,
                    gpui::linear_color_stop(gpui::white().opacity(from), 0.),
                    gpui::linear_color_stop(gpui::white().opacity(to), 0.5),
                ))
        };
        let shadow = gpui::BoxShadow {
            color: gpui::black().opacity(0.18),
            offset: gpui::point(px(0.), px(2.)),
            blur_radius: px(8.),
            spread_radius: gpui::px(0.),
        };
        let island = div()
            .relative()
            .w(gpui::px(w))
            .h(gpui::px(h))
            .rounded_full()
            .bg(c(p.window_bg))
            .shadow(vec![shadow])
            .when(light, |d| {
                d.border(gpui::px(line))
                    .border_color(gpui::black().opacity(0.08))
            })
            .when(!light, |d| {
                d.child(side(40. / 255., 0., 180.))
                    .child(side(20. / 255., 0., 0.))
                    .child(
                        div()
                            .absolute()
                            .top(gpui::px(line))
                            .left(gpui::px(line))
                            .w(gpui::px(w - 2. * line))
                            .h(gpui::px(h - 2. * line))
                            .rounded_full()
                            .bg(c(p.window_bg)),
                    )
            })
            .child(
                div()
                    .absolute()
                    .top(px(TAB_ACTIVE_SKIP))
                    .left(px(TAB_ACTIVE_SKIP))
                    .w(gpui::px(w - 2. * lg(TAB_ACTIVE_SKIP)))
                    .h(gpui::px(h - 2. * lg(TAB_ACTIVE_SKIP)))
                    .rounded_full()
                    .bg(c(p.light_button_bg_over))
                    .flex()
                    .items_center()
                    .justify_center()
                    .whitespace_nowrap()
                    .text_color(c(p.light_button_fg))
                    .child(text),
            );
        div()
            .flex_none()
            .w(gpui::px(width))
            .h(px(TABS_HEIGHT))
            .flex()
            .items_center()
            .justify_center()
            .text_size(font.size)
            .line_height(font.line_height())
            .font_weight(FontWeight::SEMIBOLD)
            .child(island)
            .into_any_element()
    }

    pub(super) fn ask_posts(&mut self, (peer, of): (PeerKey, PostsOf), more: bool) {
        let posts = self.info.posts.entry((peer, of)).or_default();
        if posts.loading {
            return;
        }
        posts.loading = true;
        self.send_profile(Request::Posts { peer, of, more });
    }

    pub(super) fn posts_page(
        &self,
        place: Place,
        entry: &Entry,
        width: f32,
        viewport: (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let archive = matches!(entry.page, InfoPage::Posts(_, PostsOf::Archive));
        let tabs = (!archive)
            .then(|| self.album_tabs(place, entry, false, width, window, cx))
            .flatten();
        let about = archive.then(|| self.archive_about(width, window));
        // `_albumsWrap` without albums is only a strip.
        let strip = (!archive && tabs.is_none()).then(|| {
            div()
                .flex_none()
                .h(px(super::body::DIVIDER))
                .bg(c(self.palette().box_divider_bg))
        });
        div()
            .w(gpui::px(width))
            .flex()
            .flex_col()
            .pb(px(MARGIN_BOTTOM))
            .children(about)
            .children(strip)
            .children(tabs)
            .child(self.posts_list(place, entry, width, viewport, window, cx))
    }

    /// `createAboutArchive`.
    fn archive_about(&self, width: f32, window: &Window) -> Div {
        let p = self.palette();
        let text = "Only you can see archived stories unless you choose to post them to your \
                    profile.";
        let lines = words::Lines {
            size: FONT,
            height: 18.,
            room: width - 2. * lg(22.),
            centered: true,
            similar: false,
        };
        div()
            .flex_none()
            .px(px(22.))
            .py(px(12.))
            .bg(c(p.box_divider_bg))
            .text_color(c(p.window_sub_text_fg))
            .child(words::text(
                "stories-archive",
                &[words::Run::new(text)],
                lines,
                window,
            ))
    }

    /// The albums of the stories and "+Add Album" (`refreshAlbumsTabs`).
    pub(super) fn album_tabs(
        &self,
        place: Place,
        entry: &Entry,
        add: bool,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (peer, _) = entry.posts()?;
        let albums = self.info.albums.get(&peer).map_or(&[][..], Vec::as_slice);
        if albums.is_empty() && !add {
            return None;
        }
        let mut tabs = Vec::new();
        if !albums.is_empty() {
            tabs.push((0, None, "All Stories".to_string()));
            tabs.extend(albums.iter().map(|a| (a.id, None, a.title.clone())));
        }
        if add {
            tabs.push((ADD_ALBUM, None, "+Add Album".to_string()));
        }
        let strip = self.sub_tabs(
            ("albums", place, self.palette().box_divider_bg),
            tabs,
            entry.album,
            width,
            window,
            cx,
            move |this, id| {
                if id == ADD_ALBUM {
                    this.show_toast("This is not available yet.", None);
                    return;
                }
                if let Some(entry) = this.info.stack_mut(place).pages.last_mut()
                    && entry.album != id
                {
                    entry.album = id;
                    this.page_opened(place);
                }
            },
        );
        Some(strip)
    }

    /// The stories of the page in their rows.
    pub(super) fn posts_list(
        &self,
        place: Place,
        entry: &Entry,
        width: f32,
        (offset, view): (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let offset = offset - entry.list_top.get();
        let posts = entry.posts().and_then(|of| self.info.posts.get(&of));
        let Some(posts) = posts.filter(|p| p.loaded) else {
            return div().h(px(80.));
        };
        if posts.list.is_empty() {
            let mine = matches!(entry.page, InfoPage::Mine(_));
            let font = scale::font(ABOUT_FONT);
            return div()
                .w_full()
                .py(px(ABOUT_SKIP))
                .flex()
                .justify_center()
                .text_size(font.size)
                .line_height(font.line_height())
                .text_color(c(self.palette().window_sub_text_fg))
                .children(mine.then_some("Your stories will be here."));
        }
        let of = entry.posts().map_or(PostsOf::Saved, |(_, of)| of);
        let (count, side, left) = self.post_columns(of, posts.count(), width);
        let skip = lg(SKIP);
        let step = (side * RATIO).floor() + skip;
        let rows = posts.list.len().div_ceil(count);
        // Only what is on the screen.
        let from = ((offset / step).floor().max(1.) as usize - 1) * count;
        let till =
            ((((offset + view) / step).ceil().max(0.) as usize + 1) * count).min(posts.list.len());
        // Where they are in the content: known a frame later.
        let (top, scroll) = (entry.list_top.clone(), entry.scroll.clone());
        let me = cx.entity().downgrade();
        let measure = canvas(
            move |bounds, _, cx| {
                let at = f32::from(bounds.origin.y)
                    - f32::from(scroll.bounds().origin.y)
                    - f32::from(scroll.offset().y);
                if (top.replace(at) - at).abs() > 1. {
                    cx.defer(move |cx| {
                        let _ = me.update(cx, |_, cx| cx.notify());
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        div()
            .relative()
            .flex_none()
            .mt(px(MARGIN_TOP))
            .w(gpui::px(width))
            .h(gpui::px(rows as f32 * step))
            .children((from.min(till)..till).map(|i| {
                let at = (
                    left + (i % count) as f32 * (side + skip),
                    (i / count) as f32 * step,
                );
                self.post_cell(place, &posts.list[i], at, (side, step - skip), window, cx)
            }))
            .child(measure)
    }

    /// The day of the stories at the top, over them while the page moves
    /// (`ListWidget`'s floating date).
    pub(super) fn posts_date(
        &self,
        of: (PeerKey, PostsOf),
        width: f32,
        offset: f32,
        window: &Window,
    ) -> Option<Div> {
        let posts = self.info.posts.get(&of)?;
        let now = Instant::now();
        let ms = |t: Instant| (now - t).as_secs_f32() * 1000.;
        let gone = |stood: Instant| ms(stood) >= DATE_STAYS + DATE_MS;
        let (at, stood, shown) = posts.moved.get().unwrap_or((offset, now, None));
        // Only once the stories are at the top: over them it has nothing to tell, and
        // goes at once (`ListWidget::visibleTopBottomUpdated`).
        let (stood, shown) = if offset <= 0. {
            let leaves = now.checked_sub(Duration::from_millis(DATE_STAYS as u64));
            let stood = leaves.map_or(stood, |t| stood.min(t));
            (stood, shown.filter(|_| !gone(stood)))
        } else if (at - offset).abs() > 0.5 {
            let shown = shown.filter(|_| !gone(stood)).unwrap_or(now);
            (now, Some(shown))
        } else {
            (stood, shown.filter(|_| !gone(stood)))
        };
        posts.moved.set(Some((offset, stood, shown)));
        let appear = (ms(shown?) / DATE_MS).min(1.);
        let leave = ((ms(stood) - DATE_STAYS) / DATE_MS).clamp(0., 1.);
        crate::repaint::after_ms(16);
        let (count, side, _) = self.post_columns(of.1, posts.count(), width);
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
    pub(super) fn posts_total(&self, of: (PeerKey, PostsOf)) -> i32 {
        self.info.posts.get(&of).map_or(0, |p| p.total)
    }

    pub(super) fn open_posts(&mut self, place: Place, peer: PeerKey, cx: &mut Context<Self>) {
        self.push_page(place, InfoPage::Posts(peer, PostsOf::Saved), cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_in_the_layer() {
        assert_eq!(post_grid(lg(392.), 0).0, 5);
        assert_eq!(post_grid(10., 0).0, 1);
        assert_eq!(preview_grid(lg(392.), 9).0, 4);
        assert_eq!(preview_grid(lg(392.), 2).0, 2);
    }
}
