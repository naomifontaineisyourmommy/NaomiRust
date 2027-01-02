//! The songs of the row played now, under the player's bar (`Media::Player::Panel`).

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, ScrollHandle,
    StatefulInteractiveElement, Styled, Window, div, point,
};

use super::bar::{Drag, HEIGHT, Held};
use super::{Heard, List, MainView};
use crate::scale::{lg, px};
use crate::ui::c;
use crate::ui::media_list::{
    ListId, MediaKind, MediaList, MediaRow, SONG_PADDING, SONG_THUMB, document_title,
};

/// `mediaPlayerPanelWidth`, `mediaPlayerListHeightMax`, `mediaPlayerListMarginBottom`.
const WIDTH: f32 = 344.;
const LIST_MAX: f32 = 280.;
const MARGIN_BOTTOM: f32 = 10.;
/// `infoMediaMargin`.
const MARGIN: (f32, f32) = (6., 2.);
/// `mediaPlayerScroll` (`defaultSolidScroll`).
const BAR: f32 = 4.;
const BAR_ZONE: f32 = 10.;
const BAR_DELTA: f32 = 10.;
const BAR_MIN: f32 = 20.;

#[derive(Default)]
pub(super) struct Panel {
    pub list: MediaList,
    scroll: ScrollHandle,
    /// Where the scrollbar was taken, and the scroll then.
    from: Option<(f32, f32)>,
}

impl Panel {
    pub fn len(&self) -> usize {
        self.list.rows.len()
    }
}

/// How tall its rows are, and the part of it that is seen.
fn heights(rows: usize) -> (f32, f32) {
    let row = lg(SONG_PADDING.1) + lg(SONG_THUMB) + lg(SONG_PADDING.3);
    let all = lg(MARGIN.0) + row * rows as f32 + lg(MARGIN.1);
    (all, all.min(lg(LIST_MAX)))
}

/// The scrollbar: how long it is and how far it goes.
fn scrollbar(rows: usize) -> Option<(f32, f32)> {
    let (all, seen) = heights(rows);
    let track = seen - 2. * lg(BAR_DELTA);
    let bar = (track * seen / all).max(lg(BAR_MIN));
    (all > seen).then_some((bar, track - bar))
}

impl MainView {
    /// The list of the player.
    pub(in crate::ui) fn player_list(&self) -> &MediaList {
        &self.player.bar.drops.panel.list
    }

    pub(in crate::ui) fn player_list_mut(&mut self) -> &mut MediaList {
        &mut self.player.bar.drops.panel.list
    }

    /// The player's list is another account's.
    pub(in crate::ui) fn plays_another(&self) -> bool {
        (self.player.song.as_ref()).is_some_and(|s| s.origin.account != self.player.account)
    }

    /// How a row of a list looks when it is the one played now.
    pub(in crate::ui) fn row_heard(&self, id: ListId, row: &MediaRow) -> Option<Heard> {
        let doc = row.doc.as_ref()?.id;
        match &self.player.song {
            Some(song) if id == ListId::Player => song
                .is(song.origin.account, row.key, doc)
                .then(|| self.heard_in(song))
                .flatten(),
            _ => self.heard(row.key, doc),
        }
    }

    /// The row of songs is another one, or has more.
    pub(super) fn panel_changed(&mut self) {
        let Some(song) = &self.player.song else {
            self.player.bar.drops.panel.list.clear();
            return;
        };
        let peer = song.origin.list.peer();
        let mut rows: Vec<MediaRow> = (song.queue.tracks().iter())
            .map(|track| MediaRow {
                key: (peer, track.id),
                kind: MediaKind::Music,
                date: track.item.as_ref().map_or(0, |i| i.date),
                name: document_title(&track.doc),
                doc: Some(track.doc.clone()),
                photo: None,
                spoiler: false,
                link: None,
                unplayed: false,
                message: track.item.clone(),
                download: None,
            })
            .collect();
        // The newest first, as in the shared music; a profile's as they are.
        if matches!(song.origin.list, List::Chat { .. }) {
            rows.reverse();
        }
        // Newer songs come above: what is seen stays.
        let first = self.player.bar.drops.panel.list.rows.first().map(|r| r.key);
        let above = first.and_then(|key| rows.iter().position(|r| r.key == key));
        let panel = &mut self.player.bar.drops.panel;
        if let Some(above) = above.filter(|n| *n > 0) {
            let row = lg(SONG_PADDING.1) + lg(SONG_THUMB) + lg(SONG_PADDING.3);
            let offset = panel.scroll.offset();
            let y = offset.y - gpui::px(row * above as f32);
            panel.scroll.set_offset(point(offset.x, y));
        }
        panel.list.set_rows(rows);
    }

    /// `Panel::scrollPlaylistToCurrentTrack`.
    pub(super) fn panel_opened(&mut self) {
        let Some(id) = self.player.song.as_ref().map(|s| s.track.id) else {
            return;
        };
        let panel = &mut self.player.bar.drops.panel;
        let rows = &panel.list.rows;
        let at = rows.iter().position(|r| r.key.1 == id).unwrap_or(0);
        let row = lg(SONG_PADDING.1) + lg(SONG_THUMB) + lg(SONG_PADDING.3);
        let (all, seen) = heights(rows.len());
        let y = (row * at as f32).clamp(0., all - seen);
        panel.scroll.set_offset(point(gpui::px(0.), gpui::px(-y)));
    }

    pub(super) fn panel_dragged(&mut self, y: f32, drag: Drag) {
        let panel = &mut self.player.bar.drops.panel;
        let (all, seen) = heights(panel.len());
        let Some((bar, run)) = scrollbar(panel.len()) else {
            return;
        };
        let y = y * seen - lg(BAR_DELTA);
        let now = -f32::from(panel.scroll.offset().y);
        let max = all - seen;
        if drag == Drag::Start {
            let top = run * now / max;
            // Past the bar: its middle comes under the mouse.
            let scroll = if (top..top + bar).contains(&y) {
                now
            } else {
                ((y - bar / 2.) / run.max(1.) * max).clamp(0., max)
            };
            panel.from = Some((y, scroll));
        }
        let Some((from, scroll)) = panel.from else {
            return;
        };
        let to = (scroll + (y - from) / run.max(1.) * max).clamp(0., max);
        panel.scroll.set_offset(point(gpui::px(0.), gpui::px(-to)));
        if drag == Drag::End {
            panel.from = None;
        }
    }

    /// Where it is, its size and what is in it.
    #[allow(clippy::type_complexity)]
    pub(super) fn render_song_list(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<((f32, f32), (f32, f32), AnyElement)> {
        let p = self.palette();
        let drops = &self.player.bar.drops;
        let panel = &drops.panel;
        let (_, seen) = heights(panel.len());
        let w = lg(WIDTH);
        // `bestPositionFor`: the button of the first song under the mouse.
        let right = f32::from(window.viewport_size().width) - w;
        let x = (drops.list_x - lg(SONG_PADDING.0) - lg(SONG_THUMB) / 2.).floor();
        let x = x.min(right).max(0.);
        let y = lg(crate::ui::TITLE_HEIGHT) + lg(HEIGHT);
        let offset = -f32::from(panel.scroll.offset().y);
        let list = self.render_media_list(
            ListId::Player,
            MediaKind::Music,
            w,
            ((offset - lg(MARGIN.0)).max(0.), seen),
            false,
            window,
            cx,
        );
        let (all, _) = heights(panel.len());
        let bar = scrollbar(panel.len()).map(|(bar, run)| {
            div()
                .absolute()
                .top_0()
                .right_0()
                .w(px(BAR_ZONE))
                .h(gpui::px(seen))
                .child(
                    div()
                        .absolute()
                        .right(px((BAR_ZONE - BAR) / 2.))
                        .top(gpui::px(lg(BAR_DELTA) + run * offset / (all - seen)))
                        .w(px(BAR))
                        .h(gpui::px(bar))
                        .rounded(px(BAR / 2.))
                        .bg(c(p.scroll_bar_bg)),
                )
                .child(self.drag_zone(Held::List))
        });
        let content = div()
            .relative()
            .child(
                div()
                    .id("player-songs")
                    .w(gpui::px(w))
                    .h(gpui::px(seen))
                    .overflow_y_scroll()
                    .track_scroll(&panel.scroll)
                    .on_scroll_wheel(cx.listener(|_, _, _, cx| cx.notify()))
                    .child(div().pt(px(MARGIN.0)).pb(px(MARGIN.1)).child(list)),
            )
            .children(bar);
        let size = (w, seen + lg(MARGIN_BOTTOM));
        Some(((x, y), size, content.into_any_element()))
    }
}
