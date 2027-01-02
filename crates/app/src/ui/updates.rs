//! What the data thread tells the window.

use super::*;

impl MainView {
    /// The window gained or lost focus: messages count as seen only in an active window.
    pub fn window_activation_changed(&mut self, active: bool) {
        self.window_active = active;
        if active && self.stick_to_bottom {
            self.mark_read(self.messages.len());
        }
    }

    pub(crate) fn apply(&mut self, update: Update, cx: &mut Context<Self>) {
        self.player_update(&update, cx);
        match update {
            Update::Stories(view) => {
                self.stories_changed(view);
                cx.notify();
            }
            Update::Search(answer) => {
                self.search_answered(answer);
                cx.notify();
            }
            Update::Poll(answer) => self.poll_answered(answer),
            // `player_update` took it.
            Update::Player(_) => {}
            Update::Profile(answer) => self.profile_answered(answer, cx),
            Update::Community(view) => {
                self.community_came(*view, cx);
                cx.notify();
            }
            Update::BotMenu { peer, menu } => {
                let known = (self.dialogs.iter_mut())
                    .chain(self.extra_chats.values_mut())
                    .chain(self.folder_lists.values_mut().flatten());
                for d in known.filter(|d| d.peer == peer) {
                    d.extra.bot_menu = menu.clone();
                }
                cx.notify();
            }
            Update::CustomEmoji { doc, bytes } => {
                crate::custom_emoji::loaded(&doc, bytes);
                cx.notify();
            }
            Update::CustomEmojiFailed(id) => crate::custom_emoji::failed(id),
            Update::EmojiKeywords {
                remote,
                lang,
                version,
                changes,
            } => {
                let changes = changes
                    .into_iter()
                    .map(|c| {
                        if c.added {
                            tdr_emoji::keywords::Change::Add {
                                keyword: c.keyword,
                                emoticons: c.emoticons,
                            }
                        } else {
                            tdr_emoji::keywords::Change::Delete {
                                keyword: c.keyword,
                                emoticons: c.emoticons,
                            }
                        }
                    })
                    .collect();
                crate::emoji_suggest::apply_difference(remote, &lang, version, changes);
                self.emoji_keywords_came(cx);
            }
            Update::AvailableReactions {
                list,
                top,
                recent,
                tags,
                my_tags,
            } => {
                self.reactions_came(list, top, recent, (tags, my_tags));
                cx.notify();
            }
            Update::MediaImage { key, image, size } => {
                self.media_picture_came(key, Some((image, size)));
                cx.notify();
            }
            Update::MediaFailed(key) => {
                self.media_view_loading(&key, None, cx);
                self.media_picture_came(key, None);
            }
            Update::MediaProgress { key, loaded } => {
                self.media_view_loading(&key, Some(loaded), cx);
                self.media_progress_came(key, loaded);
                cx.notify();
            }
            Update::MediaView(answer) => self.media_view_answered(answer, cx),
            Update::VideoUserpic(found) => {
                self.video_userpic_came(found);
                cx.notify();
            }
            Update::VideoStream { key, file } => {
                self.media_view_stream(&key, &file, cx);
                self.video_stream_came(key, file);
                cx.notify();
            }
            Update::DocumentState { key, loaded, path } => {
                self.document_state_came(key.clone(), loaded);
                self.document_path_came(&key, path, cx);
                cx.notify();
            }
            Update::Downloads(items) => {
                self.downloads_came(items);
                cx.notify();
            }
            Update::DownloadStarted(item) => {
                self.download_started(item);
                cx.notify();
            }
            Update::DownloadDone(item) => {
                self.download_done(item, cx);
                cx.notify();
            }
            Update::DownloadGone { key, failed } => {
                self.download_gone(&key, failed, cx);
                cx.notify();
            }
            Update::Statuses(lists) => {
                self.statuses_came(lists);
                cx.notify();
            }
            Update::Dice(emoji, list) => {
                self.dice_came(emoji, list);
                cx.notify();
            }
            Update::Greetings(list) => {
                self.greetings_came(list);
                cx.notify();
            }
            Update::GiveawayInfo(info) => {
                self.giveaway_info_came(info);
                cx.notify();
            }
            Update::GiftBoxes(boxes) => {
                self.gift_boxes_came(boxes);
                cx.notify();
            }
            Update::AnimatedEmoji(list) => {
                self.animated_emoji_came(list);
                cx.notify();
            }
            Update::PremiumOptions(options) => {
                self.premium_ui.set_options(options);
                cx.notify();
            }
            Update::SavedTags(tags) => {
                self.reactions_ui.my_tags = tags;
                cx.notify();
            }
            Update::EmojiGroups(groups) => {
                self.emoji_panel.groups = groups;
                cx.notify();
            }
            Update::EmojiSets {
                installed,
                featured,
            } => {
                self.emoji_panel.set_sets(installed, featured);
                cx.notify();
            }
            Update::Stickers(answer) => self.stickers_answer(answer, cx),
            Update::SendFiles(answer) => self.send_files_answer(answer, cx),
            Update::EmojiSetLoaded { set, found } => {
                if let Some(found) = &found {
                    self.sticker_set_loaded(found);
                }
                self.status_set_came(&set, found.as_ref());
                self.emoji_set_loaded(set, found);
                cx.notify();
            }
            Update::Archive(info) => {
                // An emptied archive closes (`Widget::refreshFolderTopBar`).
                if info.is_none() && self.archive_open {
                    self.archive_open = false;
                    self.dialogs = self
                        .folder_lists
                        .get(&self.active_folder)
                        .cloned()
                        .unwrap_or_default();
                    let _ = self.commands.send(Command::CloseArchive);
                }
                self.archive = info;
            }
            Update::Dialogs { folder, mut list } => {
                // A list that was not there yet fades in over its placeholders.
                if folder == self.shown_list_id() && self.list_loading() {
                    self.list_appear = Some(Instant::now());
                }
                // `Data::ChatFilters`: every folder's list is kept; a list arriving for
                // another folder than the open one waits there.
                self.folder_lists.insert(folder, list.clone());
                if folder != self.shown_list_id() {
                    return;
                }
                // The open chat stays open when the list no longer has it (another
                // folder is shown): its header data is kept aside.
                if let Some(peer) = self.selected
                    && !list.iter().any(|d| d.peer == peer)
                    && let Some(item) = self.dialogs.iter().find(|d| d.peer == peer)
                {
                    self.extra_chats.insert(peer, item.clone());
                }
                if let Some((order, at)) = &self.pinned_override {
                    let current: Vec<PeerKey> = list
                        .iter()
                        .take_while(|d| d.pinned)
                        .map(|d| d.peer)
                        .collect();
                    if current == *order || at.elapsed() > Duration::from_secs(5) {
                        self.pinned_override = None;
                    } else {
                        apply_pinned_order(&mut list, order);
                    }
                }
                if self.pin_drag.is_some() {
                    apply_pinned_order(&mut list, &self.pinned_order());
                }
                if self.dialogs.is_empty() {
                    tracing::info!(elapsed = ?crate::STARTED.elapsed(), chats = list.len(), "ui: chat list received");
                }
                self.dialogs = list;
                if let Some(peer) = self.reveal_pending
                    && self.selected == Some(peer)
                {
                    self.reveal_in_list(peer);
                }
                if let Some(i) = self.open_on_start.take()
                    && let Some(peer) = self.dialogs.get(i).map(|d| d.peer)
                {
                    self.start_opening(peer);
                }
                self.open_uploads_chat();
            }
            Update::CommentsFailed { channel } => {
                let opening = self.thread.as_ref().is_some_and(|t| {
                    t.root.is_none() && matches!(t.kind, threads::ThreadKind::Comments)
                });
                if opening && self.back_stack.last().is_some_and(|p| p.peer == channel) {
                    self.thread = None;
                    self.step_back(false, cx);
                }
            }
            Update::ThreadCount { peer, root, count } => {
                if self.selected == Some(peer)
                    && let Some(t) = &mut self.thread
                    && t.root.is_none_or(|r| r == root)
                {
                    t.count = Some(count);
                }
            }
            Update::Topics { peer, topics } => {
                if let Some(forum) = &mut self.forum
                    && forum.peer == peer
                {
                    if forum.topics.is_none() {
                        forum.appear = Some(Instant::now());
                    }
                    forum.topics = Some(topics);
                }
            }
            Update::History {
                peer,
                messages,
                complete,
                newer,
                focus,
                thread,
            } => {
                // A thread's history goes to the thread view, the chat's to the chat.
                let view_root = self.thread.as_ref().map(|t| t.root);
                let ours = match (&mut self.thread, thread) {
                    (None, None) => true,
                    (Some(t), Some(root)) if t.root.is_none_or(|r| r == root) => {
                        t.root = Some(root);
                        true
                    }
                    _ => false,
                };
                if crate::profile::thread_log() {
                    eprintln!(
                        "[thread] history peer={peer:?} thread={thread:?} view={view_root:?}                          selected={} ours={ours} n={} complete={complete} newer={newer}",
                        self.selected == Some(peer),
                        messages.len()
                    );
                }
                if self.selected == Some(peer) && ours {
                    self.history_complete = complete;
                    self.loading_older = false;
                    self.loading_newer = false;
                    self.newer_available = newer;
                    if newer {
                        self.stick_to_bottom = false;
                    }
                    if let Some(id) = focus {
                        if messages.iter().any(|m| m.id == id) {
                            self.pending_focus = Some(id);
                            self.unread_target = None;
                            self.stick_to_bottom = false;
                        } else {
                            // `countInitialScrollTop`: shown as usual, with a toast.
                            self.pending_focus = None;
                            self.show_toast("Message doesn't exist.", None);
                        }
                    }
                    self.polls_came(&messages);
                    let mut messages = self.merge_pending(peer, messages);
                    self.show_media_edits(peer, &mut messages);
                    self.apply_transcripts(&mut messages, true);
                    self.set_messages(messages);
                    // A short chat may not fill the view, so no scroll would ever ask for more.
                    if self.messages.len() < 20 {
                        self.load_older();
                    }
                }
            }
            Update::Draft { peer, text } => {
                // tdesktop's `applyCloudDraft`: the open chat's field shows it at once.
                self.drafts.insert(peer, text.clone());
                if self.selected == Some(peer) {
                    self.draft_generation += 1;
                    self.draft_dirty_since = None;
                    let text = text.unwrap_or_default();
                    let tags = self.tags_of(peer, &text);
                    self.set_draft_text(text, tags, cx);
                }
            }
            Update::ChatInfo(item) => {
                if crate::profile::thread_log() {
                    eprintln!("[thread] chat info peer={:?}", item.peer);
                }
                self.extra_chats.insert(item.peer, *item);
            }
            Update::Pinned { peer, list } => self.set_pinned(peer, list),
            Update::OpenUrl(url) => cx.open_url(&url),
            Update::SendAction {
                peer,
                root,
                user,
                name,
                action,
            } => self.send_action_came(peer, root, user, name, action, cx),
            Update::Transcript {
                peer,
                msg_id,
                state,
            } => self.transcript_came(peer, msg_id, state),
            Update::TranscribeTrials { left, until } => self.trials_came(left, until),
            Update::SendFailed { peer, text } => self.send_failed(peer, text, cx),
            Update::Edited { peer, id, error } => self.edited(peer, id, error, cx),
            Update::ForwardTargets { list, folders } => {
                self.share_targets_came(&list, folders);
                self.forward_targets_came(list);
            }
            Update::ShareTopics { peer, topics } => self.share_topics_came(peer, topics),
            Update::PostLink(url) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(url));
                let icon = Some(crate::toast::ToastIcon::Copy);
                self.show_toast("Link copied to clipboard.", icon);
            }
            Update::UnreadReactions { peer, ids } => {
                let seen = &self.reactions_seen;
                let ids: Vec<i32> = ids
                    .into_iter()
                    .filter(|id| !seen.contains(&(peer, *id)))
                    .collect();
                self.unread_reactions.insert(peer, ids);
            }
            Update::BotAnswered { peer, msg_id } => {
                self.bot_loading
                    .retain(|&(p, m, _, _), _| !(p == peer && m == msg_id));
            }
            Update::Wallpaper { peer, wallpaper } => {
                // The cache's copy first, the server's after: the same one
                // keeps its picture.
                let same =
                    self.chat_wallpapers
                        .get(&peer)
                        .is_some_and(|old| match (old, &wallpaper) {
                            (Some(a), Some(b)) => a == b,
                            (None, None) => true,
                            _ => false,
                        });
                if !same {
                    self.chat_wallpapers.insert(peer, wallpaper);
                    if let Some(ix) = self
                        .chat_wallpaper_images
                        .iter()
                        .position(|i| i.peer == peer)
                    {
                        let old = self.chat_wallpaper_images.remove(ix);
                        cx.drop_image(old.image, None);
                    }
                }
            }
            Update::SendAs { peer, list, chosen } => {
                self.send_as.insert(peer, (list, chosen));
            }
            Update::Members { peer, text } => {
                self.members.insert(peer, text);
            }
            Update::Userpic {
                peer,
                photo_id,
                image,
                bytes,
            } => {
                self.userpics.insert(
                    peer,
                    Userpic {
                        photo_id,
                        bytes,
                        image: RefCell::new(Some(image)),
                        used: std::cell::Cell::new(Instant::now()),
                    },
                );
            }
            Update::Connected(connected) => self.set_connected(connected, cx),
            // The accounts keep these (the menu reads them there).
            Update::Me(_) | Update::AccountState(_) => {}
            Update::Folders(list) => {
                if !list.iter().any(|f| f.id == self.active_folder) {
                    self.active_folder = 0;
                }
                self.folders = list;
            }
            Update::Deleted { peer, ids } => {
                self.info_deleted(peer, &ids);
                self.media_view_deleted(peer, &ids, cx);
                self.player_deleted(peer, &ids);
                self.media_edits_deleted(peer, &ids);
                if self.selected == Some(peer) {
                    self.dissolve.deleted(ids);
                }
            }
            Update::Toast(text) => self.show_toast(&text, None),
            Update::AiComposed { serial, result } => self.ai_composed(serial, result, cx),
            Update::AiTones(tones) => self.ai_tones_updated(tones, cx),
            Update::AiToneCreated(result) => self.ai_tone_created(result, cx),
            Update::AiToneUpdated(result) => self.ai_tone_updated(result, cx),
            Update::AiToneResolved { slug, result } => self.ai_tone_resolved(slug, result, cx),
            Update::AiToneExample { serial, result } => self.ai_tone_example(serial, result, cx),
            Update::AiToneSaved(result) => self.ai_tone_saved(result, cx),
            Update::PhoneResolved { phone, user } => self.phone_resolved(&phone, user),
            Update::BankCard { number, data } => self.bank_card_resolved(&number, data),
            Update::Resolved {
                peer,
                profile: true,
                ..
            } => self.show_peer_info(peer, cx),
            Update::Resolved { peer, msg_id, .. } => {
                // From a profile's text: the chat takes its place.
                if self.layers.special() == Some(layers::Special::Profile) {
                    self.layers.hide_all();
                }
                self.text_ui.pending_open = Some((peer, msg_id));
                // The Premium bot's chat opens from its page.
                if self.layers.settings_shown() && self.layers.page() == layers::Page::Premium {
                    self.layers.hide_all();
                }
            }
            Update::Fatal(e) => self.fatal = Some(e),
            // `Accounts` takes the account away.
            Update::LoggedOut => {}
        }
        cx.notify();
    }
}
