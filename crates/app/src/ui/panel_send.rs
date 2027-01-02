//! Sending stickers and GIFs of the panel: a click, the menus over them
//! (`SendMenu::FillSendMenu` with the stickers' and GIFs' own actions), the menu of a
//! set's title.

use crate::ui::EmojiLayer;
use std::sync::Arc;

use gpui::{App, Bounds, Context, Focusable, Pixels, Point, Window};
use tdr_data::emoji_sets::{EmojiDocument, SetInfo, SetRef};
use tdr_data::media::{DocRef, MediaView};
use tdr_data::stickers::{Known, Options, Outgoing};

use super::MainView;
use crate::bridge::Command;
use crate::bridge::stickers::{Request, Sending, known_sticker, known_view, sticker_view};
use crate::icons::Icon;
use crate::popup_menu::{Entry, MenuAction, PanelAct, PopupMenu};

/// What a click or a menu of the panel is for.
#[derive(Clone, Debug)]
pub(super) enum PanelItem {
    Sticker(EmojiDocument),
    /// A saved GIF.
    Gif(Arc<DocRef>),
    /// A GIF the bot found: its query and result.
    Found {
        query_id: i64,
        id: String,
        doc: Arc<DocRef>,
    },
}

/// The item a menu is open for.
pub(super) struct PanelMenu {
    pub(super) item: PanelItem,
    /// Where it is drawn (its effect's preview opens there).
    pub(super) cell: Option<Bounds<Pixels>>,
}

impl MainView {
    /// Messages to this chat may have effects: people only, not ourselves.
    fn effects_allowed(&self) -> bool {
        use tdr_data::describe::PeerKind as K;
        (self.selected.and_then(|p| self.chat_item(p)))
            .is_some_and(|c| !c.is_saved && matches!(c.kind, K::User | K::Bot))
    }

    /// Sends it to the open chat (`sendExistingDocument`, `sendInlineResult`).
    pub(super) fn send_panel_item(
        &mut self,
        item: PanelItem,
        options: Options,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let PanelItem::Sticker(doc) = &item
            && !doc.free
            && !self.have_premium(cx)
        {
            self.show_premium();
            return;
        }
        let document = |known| Outgoing::Document {
            known,
            caption: String::new(),
            entities: Vec::new(),
        };
        let gif_view = |doc: &DocRef| MediaView::Document {
            doc: doc.clone(),
            spoiler: false,
        };
        let (what, view) = match &item {
            PanelItem::Sticker(doc) => (
                document(Known::sticker(doc)),
                known_view(doc.id).unwrap_or_else(|| sticker_view(doc)),
            ),
            PanelItem::Gif(doc) => (document(Known::gif(doc)), gif_view(doc)),
            PanelItem::Found { query_id, id, doc } => (
                Outgoing::Found {
                    query_id: *query_id,
                    id: id.clone(),
                },
                gif_view(doc),
            ),
        };
        match &item {
            PanelItem::Sticker(doc) => self.sticker_sent(doc),
            PanelItem::Gif(doc) | PanelItem::Found { doc, .. } => self.gifs.sent(doc),
        }
        let id = self.send_media(what, view, options);
        // `MessageSendingAnimationFrom`: it flies from its cell.
        self.media_flight = (self.flight_from.take().zip(id))
            .filter(|_| !crate::profile::off("reveal"))
            .map(|(from, id)| super::media_flight::MediaFlight::new(item, from, id));
        self.emoji_panel.hide_after_sending();
        window.focus(&self.input.focus_handle(cx));
        cx.notify();
    }

    /// The message shows at once with the clock, then it goes to the server.
    /// Its copy's id, if it is shown.
    pub(super) fn send_media(
        &mut self,
        what: Outgoing,
        view: MediaView,
        options: Options,
    ) -> Option<i32> {
        let peer = self.selected?;
        let (caption, entities) = match &what {
            Outgoing::Document {
                caption, entities, ..
            } => (caption.clone(), entities.clone()),
            Outgoing::Found { .. } | Outgoing::Dice { .. } => Default::default(),
        };
        let reply = self.reply_line_for_echo(peer);
        let reply_to = self.take_reply_for_send(peer);
        self.stick_to_bottom = true;
        self.unread_bar = None;
        let id = self.echo_media(peer, &caption, &entities, view.clone(), reply);
        let _ = self
            .commands
            .send(Command::Stickers(Request::Send(Box::new(Sending {
                peer,
                what,
                reply_to,
                options,
                view,
            }))));
        id
    }

    /// `FillSendMenu` and what the item has of its own.
    pub(super) fn open_panel_menu(
        &mut self,
        item: PanelItem,
        recent: bool,
        cell: Option<Bounds<Pixels>>,
        at: Point<Pixels>,
        _: &mut Context<Self>,
    ) {
        let act = |label: &str, icon: Icon, act: PanelAct| {
            Entry::action(label, icon, MenuAction::Panel(act))
        };
        let saved_messages =
            (self.selected.and_then(|p| self.chat_item(p))).is_some_and(|c| c.is_saved);
        // Scheduled messages are not here yet: the item does nothing.
        let mut entries = if saved_messages {
            vec![Entry::action(
                "Set a reminder",
                Icon::MenuCalendar,
                MenuAction::None,
            )]
        } else {
            vec![
                act("Send without sound", Icon::MenuMute, PanelAct::Silent),
                Entry::action("Schedule message", Icon::MenuCalendar, MenuAction::None),
            ]
        };
        let inline = matches!(item, PanelItem::Found { .. });
        match &item {
            PanelItem::Sticker(doc) => {
                entries.push(if self.stickers.is_favorite(doc.id) {
                    act(
                        "Remove from Favorites",
                        Icon::MenuUnfavorite,
                        PanelAct::Unfave,
                    )
                } else {
                    act("Add to Favorites", Icon::MenuFavorite, PanelAct::Fave)
                });
                if doc.set.is_some()
                    && self.layers.current()
                        != Some(super::layers::LayerBox::Emoji(EmojiLayer::Set))
                {
                    entries.push(act(
                        "View Sticker Set",
                        Icon::MenuStickers,
                        PanelAct::ViewSet,
                    ));
                }
                if recent {
                    entries.push(act(
                        "Remove from Recent",
                        Icon::MenuDelete,
                        PanelAct::ForgetRecent,
                    ));
                }
            }
            PanelItem::Gif(doc) | PanelItem::Found { doc, .. } => {
                if !inline {
                    entries.push(act(
                        "Send GIF with caption",
                        Icon::MenuEdit,
                        PanelAct::Caption,
                    ));
                }
                entries.push(if self.gifs.is_saved(doc.id) {
                    act("Delete", Icon::MenuDelete, PanelAct::DeleteGif)
                } else {
                    act("Add to GIFs", Icon::MenuGif, PanelAct::SaveGif)
                });
            }
        }
        self.panel_menu = Some(PanelMenu { item, cell });
        self.open_popup(PopupMenu::new(entries, true, at));
        if !inline && self.effects_allowed() {
            self.attach_effects();
        }
    }

    /// What a message's menu has for its sticker or GIF (`AddDocumentActions`),
    /// and what they are for.
    pub(super) fn sticker_entries(
        &self,
        item: &crate::bridge::MessageItem,
        e: &mut Vec<Entry>,
    ) -> Option<PanelMenu> {
        use tdr_data::media::DocKind;
        let Some(MediaView::Document { doc, .. }) = item.media_view.as_deref() else {
            return None;
        };
        let act = |label: &str, icon: Icon, act: PanelAct| {
            Entry::action(label, icon, MenuAction::Panel(act))
        };
        match doc.kind {
            DocKind::Gif if !item.perms.noforwards && item.id > 0 => {
                e.push(act("Add to GIFs", Icon::MenuGif, PanelAct::SaveGif));
                Some(PanelMenu {
                    item: PanelItem::Gif(Arc::new(doc.clone())),
                    cell: None,
                })
            }
            DocKind::Sticker => {
                let doc = known_sticker(doc.id)?;
                if let Some((id, _)) = doc.set {
                    let label = if self.stickers.has_installed(id) {
                        "View Sticker Set"
                    } else {
                        "Add Stickers"
                    };
                    e.push(act(label, Icon::MenuStickers, PanelAct::ViewSet));
                }
                e.push(if self.stickers.is_favorite(doc.id) {
                    act(
                        "Remove from Favorites",
                        Icon::MenuUnfavorite,
                        PanelAct::Unfave,
                    )
                } else {
                    act("Add to Favorites", Icon::MenuFavorite, PanelAct::Fave)
                });
                Some(PanelMenu {
                    item: PanelItem::Sticker(doc),
                    cell: None,
                })
            }
            _ => None,
        }
    }

    /// A click on a message's sticker opens its set.
    pub(super) fn open_sticker(&mut self, id: i64) {
        if let Some((id, hash)) = known_sticker(id).and_then(|d| d.set) {
            self.open_emoji_set_box(SetRef::Id(id, hash));
        }
    }

    /// `fillSetContextMenu`.
    pub(super) fn open_sticker_set_menu(&mut self, info: &SetInfo, at: Point<Pixels>) {
        let set = (info.id, info.access_hash);
        let link = format!("https://t.me/addstickers/{}", info.short_name);
        let mut entries = Vec::new();
        let installed = self.stickers.has_installed(info.id);
        if !installed {
            entries.push(Entry::action(
                "Add stickers",
                Icon::MenuAdd,
                MenuAction::Panel(PanelAct::AddSet(set.0, set.1)),
            ));
        }
        entries.extend([
            Entry::action(
                "Share",
                Icon::MenuShare,
                MenuAction::ShareLink(link.clone()),
            ),
            Entry::action(
                "Copy Link",
                Icon::MenuLink,
                MenuAction::Copy(link, Some("Link copied to clipboard.")),
            ),
        ]);
        if installed {
            entries.extend([
                Entry::WideSeparator,
                Entry::attention(
                    "Remove",
                    Icon::MenuDelete,
                    MenuAction::Panel(PanelAct::RemoveSet(set.0)),
                ),
            ]);
        }
        self.open_popup(PopupMenu::new(entries, true, at));
    }

    pub(super) fn panel_act(&mut self, act: PanelAct, window: &mut Window, cx: &mut Context<Self>) {
        match act {
            PanelAct::AddSet(id, hash) => {
                self.toggle_sticker_set(SetRef::Id(id, hash), true);
                return;
            }
            PanelAct::RemoveSet(id) => {
                if let Some(info) = self.sticker_set_info(id) {
                    self.ask_remove_stickers(&info);
                }
                return;
            }
            PanelAct::ArchiveSet(id, hash) => {
                self.archive_sticker_set(SetRef::Id(id, hash));
                return;
            }
            PanelAct::EffectSilent => {
                self.send_with_effect(true, window, cx);
                return;
            }
            PanelAct::CaptionSilent => {
                self.send_gif_caption(true, window, cx);
                return;
            }
            PanelAct::CaptionSpoiler => {
                self.toggle_caption_spoiler();
                return;
            }
            _ => {}
        }
        let Some(menu) = self.panel_menu.take() else {
            return;
        };
        let known = match &menu.item {
            PanelItem::Sticker(doc) => Known::sticker(doc),
            PanelItem::Gif(doc) | PanelItem::Found { doc, .. } => Known::gif(doc),
        };
        match (act, menu.item) {
            (PanelAct::Silent, item) => {
                self.after_box_choice();
                let options = Options {
                    silent: true,
                    ..Default::default()
                };
                self.flight_from = menu.cell;
                self.send_panel_item(item, options, window, cx);
            }
            (PanelAct::Fave, PanelItem::Sticker(doc)) => self.fave_sticker(&doc, false),
            (PanelAct::Unfave, PanelItem::Sticker(doc)) => self.fave_sticker(&doc, true),
            (PanelAct::ForgetRecent, PanelItem::Sticker(doc)) => self.forget_recent_sticker(&doc),
            (PanelAct::ViewSet, PanelItem::Sticker(doc)) => {
                if let Some((id, hash)) = doc.set {
                    self.open_emoji_set_box(SetRef::Id(id, hash));
                }
            }
            (PanelAct::Caption, PanelItem::Gif(doc)) => self.open_gif_caption(doc, window, cx),
            (PanelAct::SaveGif, PanelItem::Gif(doc) | PanelItem::Found { doc, .. }) => {
                self.gifs.sent(&doc);
                self.ask_save_gif(known, false);
            }
            (PanelAct::DeleteGif, PanelItem::Gif(doc) | PanelItem::Found { doc, .. }) => {
                self.gifs.forget(doc.id);
                self.ask_save_gif(known, true);
            }
            _ => {}
        }
    }

    fn archive_sticker_set(&mut self, set: SetRef) {
        let _ = self
            .commands
            .send(Command::Stickers(Request::ArchiveSet(set)));
        self.layers.hide_layer();
        self.show_toast("Sticker set has been archived.", None);
    }

    pub(super) fn ask_save_gif(&self, known: Known, unsave: bool) {
        let _ = self
            .commands
            .send(Command::Stickers(Request::SaveGif { known, unsave }));
    }

    /// A sticker chosen in its set's box: the box goes.
    pub(super) fn after_box_choice(&mut self) {
        if self.layers.current() == Some(super::layers::LayerBox::Emoji(EmojiLayer::Set)) {
            self.layers.hide_all();
        }
    }

    /// What the open chat doesn't take of the tab, in words.
    pub(super) fn panel_restriction(
        &self,
        tab: super::panel_search::PanelTab,
        _: &App,
    ) -> Option<String> {
        use super::panel_search::PanelTab;
        use tdr_data::describe::SendKind;
        let kind = match tab {
            PanelTab::Emoji => return None,
            PanelTab::Stickers => SendKind::Stickers,
            PanelTab::Gifs => SendKind::Gifs,
        };
        let ban = self.chat_item(self.selected?)?.rights.send.of(kind)?;
        Some(super::forward_options::ban_text(kind, ban))
    }
}
