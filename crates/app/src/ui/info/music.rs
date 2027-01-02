//! "Playlist" of a profile (`Info::Saved::MusicWidget`): the songs its owner keeps
//! there; the first of them is under the name.

use std::sync::Arc;

use gpui::{Context, Div, ParentElement, Styled, Window, div};
use tdr_data::media::DocRef;
use tdr_data::tdr_storage::PeerKey;

use super::{InfoPage, ListId, MediaKind, Place};
use crate::bridge::profile::Request;
use crate::scale::px;
use crate::ui::MainView;
use crate::ui::media_list::{MediaRow, document_title};

#[derive(Default)]
pub(super) struct Songs {
    list: Vec<DocRef>,
    total: i32,
    loading: bool,
    loaded: bool,
}

impl MainView {
    pub(super) fn ask_songs(&mut self, peer: PeerKey, more: bool) {
        let songs = self.info.music.entry(peer).or_default();
        let offset = if more { songs.list.len() as i32 } else { 0 };
        if songs.loading || (more && offset >= songs.total) {
            return;
        }
        songs.loading = true;
        self.send_profile(Request::Music { peer, offset });
    }

    /// The songs of a profile for the player, and whether there are more.
    pub(in crate::ui) fn profile_songs(&self, peer: PeerKey) -> (Vec<MediaRow>, bool) {
        let more = (self.info.music.get(&peer)).is_some_and(|s| (s.list.len() as i32) < s.total);
        (self.song_rows(peer), more)
    }

    pub(in crate::ui) fn ask_more_songs(&mut self, peer: PeerKey) {
        self.ask_songs(peer, true);
    }

    pub(super) fn music_came(
        &mut self,
        peer: PeerKey,
        offset: i32,
        list: Vec<DocRef>,
        total: i32,
        cx: &mut Context<Self>,
    ) {
        let songs = self.info.music.entry(peer).or_default();
        songs.loading = false;
        songs.loaded = true;
        if offset == 0 {
            songs.list.clear();
        }
        // An empty page is the end, whatever the total says.
        songs.total = if list.is_empty() {
            songs.list.len() as i32
        } else {
            total
        };
        for song in list {
            if !songs.list.iter().any(|s| s.id == song.id) {
                songs.list.push(song);
            }
        }
        for place in [Place::Layer, Place::Side] {
            if (self.info.top(place)).is_some_and(|e| e.page == InfoPage::Songs(peer)) {
                self.media_rows(place);
            }
        }
        self.player_profile_came(peer, cx);
    }

    pub(super) fn song_rows(&self, peer: PeerKey) -> Vec<MediaRow> {
        let Some(songs) = self.info.music.get(&peer) else {
            return Vec::new();
        };
        (songs.list.iter().enumerate())
            .map(|(i, song)| MediaRow {
                // They are in no message.
                key: (peer, -1 - i as i32),
                kind: MediaKind::Music,
                date: 0,
                name: document_title(song),
                doc: Some(Arc::new(song.clone())),
                photo: None,
                spoiler: false,
                link: None,
                unplayed: false,
                message: None,
                download: None,
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn songs_page(
        &self,
        place: Place,
        peer: PeerKey,
        width: f32,
        viewport: (f32, f32),
        live: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if !live || !self.info.music.get(&peer).is_some_and(|s| s.loaded) {
            return div().h(gpui::px(viewport.1));
        }
        // `infoMediaMargin`: a little air after the last one.
        div().pb(px(8.)).child(self.render_media_list(
            ListId::Profile(place),
            MediaKind::Music,
            width,
            viewport,
            false,
            window,
            cx,
        ))
    }
}
