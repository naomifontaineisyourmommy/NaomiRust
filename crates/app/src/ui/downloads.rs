//! Downloads asked for by the user: the bar under the chat list
//! (`Ui::DownloadBar`), the Downloads window (`Info::Downloads`), opening and
//! deleting saved files (`Data::DownloadManager` on the UI's side).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Context, Corners, Entity, Focusable, FontWeight, MouseButton, Window, div,
    prelude::*,
};
use tdr_data::media::FileLoc;
use tdr_data::tdr_storage::PeerKey;

use super::layers::{LayerBox, Special};
use super::media::{MediaAct, format_download};
use super::media_list::{ListId, MediaKind, MediaList, MediaRow, downloads_title};
use super::{MainView, c, px};
use crate::anim::{self, Simple};
use crate::bridge::Command;
use crate::downloads::{DownloadItem, NameType, extension, name_type};
use crate::icons::{Icon, fitted, icon};
use crate::one_line::one_line;
use crate::popup_menu::{Entry, MenuAction};
use crate::scale::{self, lg};
use crate::text_input::TextInput;

/// `kClearLoadingTimeout`.
const CLEAR_AFTER: Duration = Duration::from_secs(5);
/// `downloadBarHeight`, `slideWrapDuration`.
const BAR_HEIGHT: f32 = 46.;
const SLIDE_MS: f32 = 150.;
/// `downloadTitle*`, `downloadInfo*`, `downloadLoading*`, `downloadIconSize*`.
const TITLE_LEFT: f32 = 57.;
const TITLE_TOP: f32 = 4.;
const INFO_TOP: f32 = 23.;
const LOADING_LEFT: f32 = 15.;
const LOADING_SIZE: f32 = 24.;
const LOADING_LINE: f32 = 2.;
const ICON_SIZE: f32 = 16.;
const ICON_SIZE_DONE: f32 = 20.;
const ARROW_RIGHT: f32 = 10.;
/// `infoLayerMediaSearch`.
const SEARCH_HEIGHT: f32 = 46.;

/// The downloads the bar counts (`DownloadManager::_loading`).
#[derive(Debug, Default)]
struct BarState {
    list: Vec<Loading>,
    /// Everything is done: the bar goes then (`_clearLoadingTimer`).
    clear_at: Option<Instant>,
}

#[derive(Debug, Clone)]
struct Loading {
    item: DownloadItem,
    /// Its message is on screen: nothing to show yet (`hiddenByView`).
    hidden: bool,
    done: bool,
}

impl BarState {
    /// `addLoading`: hidden while its message is on screen and nothing else
    /// is shown.
    fn add(&mut self, item: DownloadItem, visible: bool) {
        // What was done before goes with the first new one.
        if self.list.iter().all(|l| l.done) {
            self.list.clear();
        }
        self.clear_at = None;
        self.list.retain(|l| l.item.key != item.key);
        let shown = self.list.iter().any(|l| !l.hidden);
        self.list.push(Loading {
            item,
            hidden: visible && !shown,
            done: false,
        });
    }

    /// `checkFullResolve...`/`queryItemVisibility`: once a download's message
    /// is off the screen all of them show, and stay.
    fn seen(&mut self, visible: impl Fn(PeerKey, i32) -> bool) -> bool {
        let gone = self
            .list
            .iter()
            .any(|l| l.hidden && !l.done && !visible(l.item.peer, l.item.msg_id));
        if gone {
            for l in &mut self.list {
                l.hidden = false;
            }
        }
        gone
    }

    fn done(&mut self, item: DownloadItem, now: Instant) {
        if let Some(l) = self.list.iter_mut().find(|l| l.item.key == item.key) {
            l.done = true;
            l.item = item;
        }
        if self.finished() {
            self.clear_at = Some(now + CLEAR_AFTER);
        }
    }

    fn gone(&mut self, key: &str, now: Instant) {
        self.list.retain(|l| l.item.key != key);
        if self.finished() {
            self.clear_at = self.clear_at.or(Some(now + CLEAR_AFTER));
        }
    }

    fn finished(&self) -> bool {
        !self.list.is_empty() && self.list.iter().all(|l| l.done)
    }

    /// `clearIfFinished`.
    fn clear_if_finished(&mut self) {
        if self.finished() {
            self.list.clear();
            self.clear_at = None;
        }
    }

    fn shown(&self) -> Vec<&Loading> {
        self.list.iter().filter(|l| !l.hidden).collect()
    }
}

/// What the bar shows (kept while it slides out).
#[derive(Clone)]
struct BarContent {
    single: Option<DownloadItem>,
    count: usize,
    ready: u64,
    total: u64,
    done: bool,
}

#[derive(Default)]
pub(super) struct DownloadsUi {
    bar: BarState,
    slide: Option<Simple>,
    /// The query the rows were found by.
    pub(super) query: String,
    bar_on: bool,
    last: Option<BarContent>,
    over: bool,
    /// Saved files by their documents' keys.
    paths: HashMap<String, PathBuf>,
    /// Opened as soon as they are on the disk.
    open_when_done: HashSet<String>,
    /// The list, as the bridge sent it.
    items: Vec<DownloadItem>,
    pub(super) list: MediaList,
    search: Option<Entity<TextInput>>,
    /// Asked about before opening, before deleting (the ids, all of them).
    launch: Option<PathBuf>,
    deleting: Option<(Vec<i64>, bool)>,
}

impl DownloadsUi {
    pub(super) fn loading(&self, key: &str) -> bool {
        self.bar.list.iter().any(|l| !l.done && l.item.key == key)
    }

    pub(super) fn path(&self, key: &str) -> Option<&PathBuf> {
        self.paths.get(key)
    }
}

/// `Search words` as prefixes of the name's words (`TextUtilities::PrepareSearchWords`).
fn matches_words(name: &str, query: &str) -> bool {
    let words = |text: &str| -> Vec<String> {
        text.to_lowercase()
            .split(|ch: char| !ch.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect()
    };
    let names = words(name);
    words(query)
        .iter()
        .all(|w| names.iter().any(|n| n.starts_with(w.as_str())))
}

impl MainView {
    // ----- Clicks on files -----

    /// `DocumentOpenClickHandler` and the like: a file, a photo or a video.
    pub(super) fn media_clicked(
        &mut self,
        loc: &FileLoc,
        _name: &str,
        origin: (PeerKey, i32),
        act: MediaAct,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = loc.key();
        if act == MediaAct::Open {
            let opened = self.open_media_view(loc, origin, window, cx);
            // In a link's preview: a photo opens the link, the preview's own click.
            let in_page = self.selected == Some(origin.0)
                && (self.messages.iter().find(|m| m.id == origin.1)).is_some_and(|m| {
                    matches!(
                        m.media_view.as_deref(),
                        Some(tdr_data::media::MediaView::WebPage(_))
                    )
                });
            if in_page {
                self.media_ui.page_taken.set(opened);
            }
            let photo = matches!(loc, FileLoc::Photo { .. } | FileLoc::Demo { w: 1.., .. });
            if opened || (in_page && photo) {
                return;
            }
        }
        if self.downloads_ui.loading(&key) {
            if act != MediaAct::Open {
                self.cancel_file_download(&key);
            }
            cx.notify();
            return;
        }
        let photo = matches!(loc, FileLoc::Photo { .. })
            || matches!(loc, FileLoc::Demo { w, .. } if *w > 0);
        let loaded = photo || self.document_loaded(&key);
        if act == MediaAct::Download && loaded {
            return;
        }
        // Gone from the disk since: downloaded again.
        if let Some(path) = self.downloads_ui.paths.get(&key).cloned() {
            if path.exists() {
                self.launch_file(path, cx);
                return;
            }
            self.downloads_ui.paths.remove(&key);
        }
        if act == MediaAct::Open || loaded {
            self.downloads_ui.open_when_done.insert(key.clone());
        }
        let _ = self.commands.send(Command::Download {
            loc: loc.clone(),
            origin,
            save_as: None,
        });
        cx.notify();
    }

    /// A document's items in its message's menu (`AddDocumentActions`).
    pub(super) fn document_entries(&self, item: &crate::bridge::MessageItem, e: &mut Vec<Entry>) {
        use tdr_data::media::MediaView;
        if item.id <= 0 {
            return;
        }
        let key = match item.media_view.as_deref() {
            Some(MediaView::Photo { .. }) => None,
            Some(MediaView::Document { doc, .. })
                if doc.kind != tdr_data::media::DocKind::Sticker =>
            {
                Some(doc.file().key())
            }
            _ => return,
        };
        if let Some(key) = &key {
            if self.downloads_ui.loading(key) {
                e.push(Entry::action(
                    "Cancel Download",
                    Icon::MenuCancel,
                    MenuAction::Download(DownloadAct::Cancel(key.clone())),
                ));
                return;
            }
            if let Some(path) = self.downloads_ui.path(key) {
                e.push(Entry::action(
                    "Show in Folder",
                    Icon::MenuShowInFolder,
                    MenuAction::Download(DownloadAct::ShowInFolder(path.clone())),
                ));
            }
        }
        if !item.perms.noforwards {
            e.push(Entry::action(
                "Save As...",
                Icon::MenuDownload,
                MenuAction::Download(DownloadAct::SaveAs(item.id)),
            ));
        }
    }

    /// "Save Image" over an article's photo.
    pub(super) fn save_article_photo(
        &mut self,
        id: i32,
        photo: &tdr_data::media::PhotoRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(peer), Some(size)) = (self.selected, photo.large()) else {
            return;
        };
        let date = (self.messages.iter())
            .find(|m| m.id == id)
            .map_or(0, |m| m.date);
        let name = crate::downloads::dated_name("photo", ".jpg", date);
        self.save_file_as(photo.file(size), name, (peer, id), window, cx);
    }

    /// "Save As..." in a message's menu.
    pub(super) fn save_message_as(&mut self, id: i32, window: &mut Window, cx: &mut Context<Self>) {
        use tdr_data::media::MediaView;
        let Some(peer) = self.selected else { return };
        let Some(item) = self.messages.iter().find(|m| m.id == id) else {
            return;
        };
        let (loc, name) = match item.media_view.as_deref() {
            Some(MediaView::Photo { photo, .. }) => match photo.large() {
                Some(size) => (
                    photo.file(size),
                    crate::downloads::dated_name("photo", ".jpg", item.date),
                ),
                None => return,
            },
            Some(MediaView::Document { doc, .. }) => {
                (doc.file(), crate::downloads::document_name(doc, item.date))
            }
            _ => return,
        };
        self.save_file_as(loc, name, (peer, id), window, cx);
    }

    pub(super) fn cancel_file_download(&mut self, key: &str) {
        self.downloads_ui.open_when_done.remove(key);
        let _ = self.commands.send(Command::CancelDownload(key.to_string()));
    }

    /// "Save As..." (`DocumentSaveClickHandler::SaveFile`).
    pub(super) fn save_file_as(
        &mut self,
        loc: FileLoc,
        name: String,
        origin: (PeerKey, i32),
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = crate::downloads::default_folder();
        let start = if folder.exists() {
            folder
        } else {
            folder.parent().map(Path::to_path_buf).unwrap_or_default()
        };
        let chosen = cx.prompt_for_new_path(&start, Some(&name));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(path))) = chosen.await {
                let _ = this.update(cx, |this, _| {
                    let _ = this.commands.send(Command::Download {
                        loc,
                        origin,
                        save_as: Some(path),
                    });
                });
            }
        })
        .detach();
    }

    /// `LaunchWithWarning`.
    pub(super) fn launch_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let name = path.to_string_lossy();
        if extension(&name).is_empty() {
            // "test" may launch a "test.bat" next to it.
            cx.reveal_path(&path);
        } else if name_type(&name) == NameType::Known {
            cx.open_with_system(&path);
        } else {
            self.downloads_ui.launch = Some(path);
            self.layers
                .show_layer(LayerBox::Downloads(DownloadsLayer::Launch));
        }
        cx.notify();
    }

    // ----- What the bridge says -----

    pub(super) fn document_path_came(
        &mut self,
        key: &str,
        path: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        match path {
            Some(path) => {
                self.downloads_ui
                    .paths
                    .insert(key.to_string(), path.clone());
                if self.downloads_ui.open_when_done.remove(key) {
                    self.launch_file(path, cx);
                }
            }
            None => {
                self.downloads_ui.paths.remove(key);
            }
        }
    }

    pub(super) fn download_started(&mut self, item: DownloadItem) {
        // Told again (the list was asked for): known already.
        if self.downloads_ui.loading(&item.key) {
            return;
        }
        let visible = self.message_on_screen(item.peer, item.msg_id);
        self.document_loading(item.key.clone());
        self.downloads_ui.bar.add(item, visible);
        self.refresh_downloads_list();
    }

    pub(super) fn download_done(&mut self, item: DownloadItem, cx: &mut Context<Self>) {
        let ui = &mut self.downloads_ui;
        ui.items
            .retain(|i| i.key != item.key || (i.peer, i.msg_id) != (item.peer, item.msg_id));
        ui.items.insert(0, item.clone());
        ui.bar.done(item, Instant::now());
        self.wake_for_clear(cx);
        self.refresh_downloads_list();
    }

    pub(super) fn download_gone(&mut self, key: &str, failed: bool, cx: &mut Context<Self>) {
        let asked = self.downloads_ui.open_when_done.remove(key) || self.downloads_ui.loading(key);
        self.downloads_ui.bar.gone(key, Instant::now());
        if failed && asked {
            self.show_toast("File download could not be completed.", None);
        }
        self.wake_for_clear(cx);
        self.refresh_downloads_list();
    }

    pub(super) fn downloads_came(&mut self, items: Vec<DownloadItem>) {
        self.downloads_ui.items = items;
        self.refresh_downloads_list();
    }

    fn wake_for_clear(&self, cx: &mut Context<Self>) {
        if self.downloads_ui.bar.clear_at.is_some() {
            Self::wake_after(CLEAR_AFTER + Duration::from_millis(50), cx);
        }
    }

    /// Whether a message is (partly) on screen (`queryItemVisibility`).
    fn message_on_screen(&self, peer: PeerKey, id: i32) -> bool {
        if self.selected != Some(peer) || self.layers.any() {
            return false;
        }
        let viewport = self.messages_state.viewport_bounds();
        // An album is drawn at its last message.
        let group = self
            .messages
            .iter()
            .find(|m| m.id == id)
            .and_then(|m| m.grouped_id);
        self.messages.iter().enumerate().any(|(ix, m)| {
            (m.id == id || (group.is_some() && m.grouped_id == group))
                && self
                    .messages_state
                    .bounds_for_item(ix)
                    .is_some_and(|b| b.bottom() > viewport.top() && b.top() < viewport.bottom())
        })
    }

    // ----- The list -----

    pub(super) fn downloads_query(&self, cx: &gpui::App) -> String {
        let search = self.downloads_ui.search.as_ref();
        search.map_or(String::new(), |s| s.read(cx).text().trim().to_string())
    }

    /// The rows of the Downloads: running ones and done ones, the newest
    /// first, those the query finds.
    pub(super) fn downloads_rows(&self, query: &str) -> Vec<MediaRow> {
        let ui = &self.downloads_ui;
        let running = ui.bar.list.iter().filter(|l| !l.done).map(|l| &l.item);
        let mut items: Vec<&DownloadItem> = running.chain(ui.items.iter()).collect();
        items.sort_by_key(|i| std::cmp::Reverse(i.started));
        items
            .into_iter()
            .filter(|i| {
                let doc = i.doc.as_ref().map(|d| downloads_title(d));
                let name = format!("{} {}", i.file_name(), doc.unwrap_or_default());
                matches_words(&name, query)
            })
            .map(|i| MediaRow {
                key: (i.peer, i.msg_id),
                kind: MediaKind::File,
                // `dateOverride`: when it was downloaded.
                date: (i.started / 1000) as i32,
                doc: i.doc.clone(),
                photo: None,
                spoiler: false,
                link: None,
                name: i
                    .doc
                    .as_ref()
                    .map_or_else(|| i.file_name(), |d| downloads_title(d)),
                unplayed: false,
                message: i.message.clone(),
                download: Some((i.started, i.path.clone())),
            })
            .collect()
    }

    /// Rows are read again when the list or the query changes. The query is
    /// kept by the layer's own field.
    pub(super) fn refresh_downloads_list(&mut self) {
        let rows = self.downloads_rows(&self.downloads_ui.query);
        self.downloads_ui.list.set_rows(rows);
        self.search_downloads_changed();
    }

    /// The Downloads window.
    pub(super) fn show_downloads(&mut self, cx: &mut Context<Self>) {
        let palette = self.palette();
        let search = cx.new(|cx| {
            let mut field = TextInput::new("Search", palette, cx);
            field.set_single_line(true);
            field
        });
        cx.observe(&search, |this: &mut Self, _, cx| {
            let query = this.downloads_query(cx);
            if query != this.downloads_ui.query {
                this.downloads_ui.query = query;
                this.refresh_downloads_list();
                this.layers.settings_scroll.set_offset(Default::default());
            }
            cx.notify();
        })
        .detach();
        self.downloads_ui.search = Some(search);
        self.downloads_ui.query = String::new();
        self.downloads_ui.list.clear();
        self.refresh_downloads_list();
        let _ = self.commands.send(Command::LoadDownloads);
        self.layers.show_special(Special::Downloads);
        cx.notify();
    }

    /// "Delete from disk" asks first.
    pub(super) fn ask_delete_downloads(&mut self, rows: Vec<MediaRow>) {
        let mut ids = Vec::new();
        for row in rows {
            if let Some((started, _)) = row.download {
                // One on its way is cancelled.
                let key = row.doc.as_ref().map(|d| d.file().key());
                match key.filter(|k| self.downloads_ui.loading(k)) {
                    Some(key) => self.cancel_file_download(&key),
                    None => ids.push(started),
                }
            }
        }
        if !ids.is_empty() {
            self.downloads_ui.deleting = Some((ids, false));
            self.layers
                .show_layer(LayerBox::Downloads(DownloadsLayer::Delete));
        }
    }

    fn ask_delete_all_downloads(&mut self) {
        let ids = self.downloads_ui.items.iter().map(|i| i.started).collect();
        self.downloads_ui.deleting = Some((ids, true));
        self.layers
            .show_layer(LayerBox::Downloads(DownloadsLayer::Delete));
    }

    pub(super) fn delete_all_downloads_chosen(&mut self) {
        self.ask_delete_all_downloads();
    }

    fn delete_downloads_confirmed(&mut self) {
        self.layers.hide_layer();
        let Some((ids, all)) = self.downloads_ui.deleting.take() else {
            return;
        };
        if all {
            let running: Vec<String> = self
                .downloads_ui
                .bar
                .list
                .iter()
                .filter(|l| !l.done)
                .map(|l| l.item.key.clone())
                .collect();
            for key in running {
                self.cancel_file_download(&key);
            }
        }
        self.downloads_ui.list.selected.clear();
        let _ = self.commands.send(Command::DeleteDownloads(ids));
    }

    // ----- Boxes -----

    pub(super) fn question_box(
        &self,
        text: String,
        (id, confirm, attention): (&'static str, &'static str, bool),
        window: &Window,
        cx: &mut Context<Self>,
        on_confirm: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let p = self.palette();
        let font = scale::font(14.);
        let body = div()
            .px(px(24.))
            .pt(px(24.))
            .pb(px(14.))
            .text_size(font.size)
            .line_height(px(22.))
            .text_color(c(p.box_text_fg))
            .children(text.split("\n\n").enumerate().map(|(i, part)| {
                div()
                    .when(i > 0, |d| d.mt(px(22.)))
                    .children(part.split('\n').map(|l| div().child(l.to_string())))
            }));
        let confirm = self.box_button(id, confirm, attention, window, cx, on_confirm);
        let cancel = self.box_button(
            "question-cancel",
            "Cancel",
            false,
            window,
            cx,
            |this, _, _| this.layers.hide_layer(),
        );
        self.box_frame(320., body, vec![confirm, cancel])
            .into_any_element()
    }

    pub(super) fn render_delete_downloads(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (count, all) = match &self.downloads_ui.deleting {
            Some((ids, all)) => (ids.len(), *all),
            None => (1, false),
        };
        let ask = if all {
            "Do you want to delete all files?".to_string()
        } else if count == 1 {
            "Do you want to delete this file?".to_string()
        } else {
            format!("Do you want to delete {count} files?")
        };
        let hint = if count == 1 && !all {
            "It will be deleted from your disk, but will remain accessible in the cloud."
        } else {
            "They will be deleted from your disk, but will remain accessible in the cloud."
        };
        self.question_box(
            format!("{ask}\n\n{hint}"),
            ("downloads-delete", "Delete", true),
            window,
            cx,
            |this, _, _| this.delete_downloads_confirmed(),
        )
    }

    pub(super) fn render_launch_file(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let name = self
            .downloads_ui
            .launch
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let ext = extension(&name);
        let (text, confirm) = if name_type(&name) == NameType::Executable {
            (
                format!(
                    "This file has the extension .{ext}\nIt may harm your computer.\nAre you \
                     sure you want to run it?"
                ),
                "Run",
            )
        } else if ext == "svg" {
            (
                "Opening this file can potentially expose your IP address to its creator. \
                 Continue?"
                    .to_string(),
                "Open",
            )
        } else {
            (
                format!("This file has .{ext} extension.\nAre you sure you want to open it?"),
                "Open",
            )
        };
        self.question_box(
            text,
            ("launch-file", confirm, false),
            window,
            cx,
            |this, _, cx| {
                this.layers.hide_layer();
                if let Some(path) = this.downloads_ui.launch.take() {
                    cx.open_with_system(&path);
                }
            },
        )
    }

    // ----- The window -----

    /// The Downloads layer (a section in one column): the title, "⋮", the
    /// search field and the files.
    pub(super) fn render_downloads(
        &self,
        section: bool,
        width: f32,
        max_h: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let query = self.downloads_query(cx);
        let search = self.downloads_ui.search.clone();
        let scroll = &self.layers.settings_scroll;
        let head = lg(56.) + lg(SEARCH_HEIGHT);
        let viewport = (-f32::from(scroll.offset().y), (max_h - head).max(1.));
        let list = self.render_media_list(
            ListId::Downloads,
            MediaKind::File,
            width,
            viewport,
            !query.is_empty(),
            window,
            cx,
        );
        let content = div().w_full().flex_none().child(list);
        let field = div()
            .flex_none()
            .relative()
            .h(px(SEARCH_HEIGHT))
            .cursor(gpui::CursorStyle::IBeam)
            .child(div().absolute().left(px(17.)).top(px(15.)).child(icon(
                Icon::BoxSearch,
                p.menu_icon_fg,
                window,
            )))
            .child(
                div()
                    .absolute()
                    .left(px(42.))
                    .right(px(54.))
                    .top(px(13.))
                    .children(search.clone()),
            )
            .when(!query.is_empty(), |d| {
                d.child(
                    div()
                        .absolute()
                        .right(px(6.))
                        .top(px(2.))
                        .child(self.icon_button(
                            "downloads-search-cancel",
                            Icon::InfoClose,
                            (42., 42.),
                            None,
                            ((3., 3.), 36.),
                            (p.menu_icon_fg, p.menu_icon_fg_over),
                            window,
                            cx,
                            |this, _, cx| {
                                if let Some(s) = this.downloads_ui.search.clone() {
                                    s.update(cx, |s, cx| s.set_text(String::new(), cx));
                                }
                            },
                        )),
                )
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, _, window, cx| {
                    if let Some(s) = &search {
                        window.focus(&s.focus_handle(cx));
                    }
                }),
            );
        let selection =
            self.render_media_selection(ListId::Downloads, MediaKind::File, 56., window, cx);
        self.downloads_frame(section, width, max_h, field, content, selection, window, cx)
    }

    /// The window's "⋮" menu.
    pub(super) fn open_downloads_menu(&mut self, at: gpui::Point<gpui::Pixels>) {
        let e = vec![Entry::action(
            "Delete all files",
            Icon::MenuDelete,
            MenuAction::Download(DownloadAct::DeleteAll),
        )];
        self.open_menu(e, at, super::menus::MenuTag::Other);
    }

    pub(super) fn downloads_empty(&self) -> bool {
        self.downloads_ui.items.is_empty() && !self.downloads_ui.bar.list.iter().any(|l| !l.done)
    }

    // ----- The bar -----

    fn bar_content(&self) -> Option<BarContent> {
        let shown = self.downloads_ui.bar.shown();
        if shown.is_empty() {
            return None;
        }
        let ready = |l: &Loading| {
            if l.done {
                l.item.size
            } else {
                self.loading_bytes(&l.item.key).unwrap_or(0) as u64
            }
        };
        Some(BarContent {
            single: (shown.len() == 1).then(|| shown[0].item.clone()),
            count: shown.len(),
            ready: shown.iter().map(|l| ready(l).min(l.item.size)).sum(),
            total: shown.iter().map(|l| l.item.size).sum(),
            done: shown.iter().all(|l| l.done),
        })
    }

    /// Before a frame: what went off the screen, what is over.
    pub(super) fn step_download_bar(&mut self, window: &mut Window) {
        if !self.downloads_ui.bar.list.is_empty() {
            let on_screen: HashSet<(PeerKey, i32)> = self
                .downloads_ui
                .bar
                .list
                .iter()
                .filter(|l| l.hidden && !l.done)
                .map(|l| (l.item.peer, l.item.msg_id))
                .filter(|&(peer, id)| self.message_on_screen(peer, id))
                .collect();
            self.downloads_ui
                .bar
                .seen(|peer, id| on_screen.contains(&(peer, id)));
            if self
                .downloads_ui
                .bar
                .clear_at
                .is_some_and(|at| Instant::now() >= at)
            {
                self.downloads_ui.bar.clear_if_finished();
            }
        }
        let content = self.bar_content();
        let on = content.is_some();
        if let Some(content) = content {
            self.downloads_ui.last = Some(content);
        }
        let ui = &mut self.downloads_ui;
        if on != ui.bar_on {
            let from = anim::value(&ui.slide, if ui.bar_on { 1. } else { 0. });
            ui.slide = Some(Simple::new(
                from,
                if on { 1. } else { 0. },
                SLIDE_MS,
                anim::linear,
            ));
            ui.bar_on = on;
        }
        if ui.slide.is_some_and(|a| a.animating()) {
            window.request_animation_frame();
        }
    }

    pub(super) fn render_download_bar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let ui = &self.downloads_ui;
        let progress = anim::value(&ui.slide, if ui.bar_on { 1. } else { 0. });
        if progress <= 0. {
            return None;
        }
        let content = ui.last.clone()?;
        let p = self.palette();
        let height = lg(BAR_HEIGHT);
        let title = match &content.single {
            Some(item) => item
                .doc
                .as_ref()
                .map_or_else(|| item.file_name(), |d| downloads_title(d)),
            None => format!("{} files", content.count),
        };
        let info = if !content.done {
            format_download(content.ready as usize, content.total as usize)
        } else if content.single.is_some() {
            "View in chat".into()
        } else {
            "View in downloads".into()
        };
        // The picture (or the icon on a circle) with the radial around it.
        // (`DownloadBar::paint`): `added` is the ring around the circle, which
        // grows into it when done.
        let added = 3. * LOADING_LINE;
        let size = lg(LOADING_SIZE + 2. * added);
        let thumb = content
            .single
            .as_ref()
            .and_then(|i| i.doc.as_ref())
            .and_then(|d| d.thumb().map(|t| (d.clone(), d.thumb_file(t))));
        let (inner, icon_size) = if content.done {
            (
                lg(LOADING_SIZE + 2. * (added - LOADING_LINE)),
                lg(ICON_SIZE_DONE),
            )
        } else {
            (lg(LOADING_SIZE), lg(ICON_SIZE))
        };
        let circle: AnyElement = match thumb {
            Some((doc, loc)) => {
                self.media_ui
                    .set_origin(content.single.as_ref().map(|i| (i.peer, i.msg_id)));
                let stripped = doc
                    .stripped
                    .clone()
                    .map(|b| (format!("stripped:doc:{}", doc.id), b));
                div()
                    .size(gpui::px(inner))
                    .child(self.picture_canvas(
                        Some(loc),
                        stripped,
                        p.window_bg_active,
                        Corners::all(gpui::px(inner / 2.)),
                        true,
                    ))
                    .into_any_element()
            }
            None => div()
                .size(gpui::px(inner))
                .rounded_full()
                .bg(c(p.window_bg_active))
                .flex()
                .items_center()
                .justify_center()
                .child(div().size(gpui::px(icon_size)).child(fitted(
                    Icon::DialogsDownloads,
                    p.window_fg_active,
                    window,
                )))
                .into_any_element(),
        };
        let radial = (!content.done).then(|| {
            super::media::radial_line(
                size,
                lg(LOADING_LINE),
                lg(LOADING_LINE),
                if content.total > 0 {
                    (content.ready as f32 / content.total as f32).clamp(0., 1.)
                } else {
                    0.
                },
                p.window_bg_active,
            )
        });
        let font = scale::font(13.);
        let small = scale::font(12.);
        let over = ui.over;
        let text = |left: f32, top: f32| {
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .right(px(40.))
                .overflow_hidden()
        };
        Some(
            div()
                .flex_none()
                .w_full()
                .h(gpui::px((height * progress).round()))
                .overflow_hidden()
                .child(
                    div()
                        .id("download-bar")
                        .relative()
                        .w_full()
                        .h(gpui::px(height))
                        .overflow_hidden()
                        .bg(c(if over { p.window_bg_over } else { p.window_bg }))
                        .border_t(px(1.))
                        .border_color(c(p.shadow_fg))
                        .cursor_pointer()
                        .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                            this.downloads_ui.over = *hovered;
                            cx.notify();
                        }))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.download_bar_clicked(window, cx);
                        }))
                        .child(
                            div()
                                .absolute()
                                .left(px(LOADING_LEFT - added))
                                .top(gpui::px(((height - size) / 2.).floor()))
                                .size(gpui::px(size))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(circle)
                                .children(radial),
                        )
                        .child(
                            text(TITLE_LEFT, TITLE_TOP)
                                .text_size(font.size)
                                .line_height(font.line_height())
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(c(p.window_fg))
                                .child(one_line(title)),
                        )
                        .child(
                            text(TITLE_LEFT, INFO_TOP)
                                .text_size(small.size)
                                .line_height(small.line_height())
                                .text_color(c(if content.done {
                                    p.window_active_text_fg
                                } else {
                                    p.window_sub_text_fg
                                }))
                                .child(one_line(info)),
                        )
                        .child(
                            div()
                                .absolute()
                                .right(px(ARROW_RIGHT))
                                .top_0()
                                .h_full()
                                .flex()
                                .items_center()
                                .child(icon(
                                    Icon::FastToOriginal,
                                    if over {
                                        p.menu_icon_fg_over
                                    } else {
                                        p.menu_icon_fg
                                    },
                                    window,
                                )),
                        ),
                )
                .into_any_element(),
        )
    }

    /// One file: its message; more: the Downloads.
    fn download_bar_clicked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.downloads_ui.bar.shown();
        let single = match shown.as_slice() {
            [one] => Some((one.item.peer, one.item.msg_id)),
            _ => None,
        };
        match single {
            Some((peer, id)) => self.show_message(peer, id, window, cx),
            None => self.show_downloads(cx),
        }
        self.downloads_ui.bar.clear_if_finished();
        cx.notify();
    }
}

/// The questions of the Downloads.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DownloadsLayer {
    /// "Do you want to delete this file?" (the Downloads).
    Delete,
    /// "Are you sure you want to open it?" (`LaunchWithWarning`).
    Launch,
}

impl MainView {
    pub(in crate::ui) fn render_downloads_layer(
        &self,
        layer: DownloadsLayer,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match layer {
            DownloadsLayer::Delete => self.render_delete_downloads(window, cx),
            DownloadsLayer::Launch => self.render_launch_file(window, cx),
        }
    }
}

/// Files: in a message's menu and in the Downloads.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DownloadAct {
    /// A document's download: stop it, its file, "Save As..." (a message).
    Cancel(String),
    ShowInFolder(std::path::PathBuf),
    SaveAs(i32),
    /// "Delete all files" (the Downloads).
    DeleteAll,
}

impl MainView {
    pub(in crate::ui) fn download_act(
        &mut self,
        act: DownloadAct,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match act {
            DownloadAct::Cancel(key) => self.cancel_file_download(&key),
            DownloadAct::ShowInFolder(path) => cx.reveal_path(&path),
            DownloadAct::SaveAs(id) => self.save_message_as(id, window, cx),
            DownloadAct::DeleteAll => self.delete_all_downloads_chosen(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: i32) -> DownloadItem {
        DownloadItem {
            started: i64::from(id),
            key: format!("doc:{id}"),
            path: PathBuf::new(),
            size: 10,
            peer: PeerKey::user(1),
            msg_id: id,
            doc: None,
            message: None,
        }
    }

    #[test]
    fn hidden_while_on_screen() {
        let mut bar = BarState::default();
        bar.add(item(1), true);
        bar.add(item(2), true);
        assert!(bar.shown().is_empty());
        assert!(!bar.seen(|_, _| true));
        // One of them scrolled away: both show, and stay.
        assert!(bar.seen(|_, id| id == 1));
        assert_eq!(bar.shown().len(), 2);
        assert!(!bar.seen(|_, _| true));
        assert_eq!(bar.shown().len(), 2);
        // Shown already: the next one shows at once.
        bar.add(item(3), true);
        assert_eq!(bar.shown().len(), 3);
    }

    #[test]
    fn goes_after_all_are_done() {
        let now = Instant::now();
        let mut bar = BarState::default();
        bar.add(item(1), false);
        bar.add(item(2), false);
        bar.done(item(1), now);
        assert_eq!(bar.clear_at, None);
        bar.clear_if_finished();
        assert_eq!(bar.shown().len(), 2);
        bar.gone("doc:2", now);
        assert_eq!(bar.clear_at, Some(now + CLEAR_AFTER));
        bar.clear_if_finished();
        assert!(bar.shown().is_empty());
    }

    #[test]
    fn a_new_one_replaces_the_finished() {
        let mut bar = BarState::default();
        bar.add(item(1), false);
        bar.done(item(1), Instant::now());
        bar.add(item(2), true);
        assert!(bar.shown().is_empty() && bar.clear_at.is_none());
    }

    #[test]
    fn words() {
        assert!(matches_words("Big report 2026.pdf", "rep big"));
        assert!(matches_words("a", ""));
        assert!(!matches_words("report", "port"));
    }
}
