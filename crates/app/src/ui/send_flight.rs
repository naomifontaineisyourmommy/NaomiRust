//! A sent text flying from the field into its bubble
//! (`Ui::MessageSendingTextFlight`): the field's text stays where it was
//! until the message comes, then the message rises from there to its place
//! in the list (`kDuration`), sliding sideways first (`kSlideDuration`), the
//! field's text fading into the bubble (`kFadeDuration`). The list makes room
//! for it meanwhile (`RevealHeight`) and leaves its own copy out
//! (`hasAnimatedMessage`).

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, IntoElement, ParentElement, Pixels, Point, Styled, WeakEntity, Window,
    canvas, deferred, div,
};

use tdr_data::tdr_storage::PeerKey;

use super::{MainView, PaneRef, c};
use crate::scale;
use crate::text_input::TagSpan;

/// `kDuration`, `kSlideDuration`, `kFadeDuration`, `kGiveUpTimeout`.
pub(super) const DURATION: Duration = Duration::from_millis(280);
const SLIDE: f32 = 160.;
const FADE: f32 = 110.;
const GIVE_UP: Duration = Duration::from_millis(1000);
/// `historyPaddingBottom`: the lowest a message stands in the list.
const PADDING_BOTTOM: f32 = 8.;

/// Where the flying copy's text was drawn (window coordinates).
pub(super) type TextAt = Rc<Cell<Option<Point<Pixels>>>>;

pub(super) struct SendFlight {
    /// The sent text as the field showed it.
    text: String,
    /// The field's text's top left and width (window coordinates).
    from: Point<Pixels>,
    width: f32,
    captured: Instant,
    /// The message once it came, when, and when it started to fly.
    pub(super) msg_id: Option<i32>,
    arrived: Option<Instant>,
    start: Option<Instant>,
    /// The flying row's start against its place (`_residual`).
    residual: Option<(f32, f32)>,
    /// Where the flying copy's text and row were painted last.
    text_at: Rc<Cell<Option<Point<Pixels>>>>,
    row_at: Rc<Cell<Option<Bounds<Pixels>>>>,
}

/// `RiseProgress`: `CubicBezier(0.25, 0.1, 0.25, 1)`.
pub(super) fn rise(t: f32) -> f32 {
    crate::anim::cubic_bezier((0.25, 0.1), (0.25, 1.), t)
}

impl SendFlight {
    pub(super) fn new(text: String, from: Point<Pixels>, width: f32) -> Self {
        Self {
            text,
            from,
            width,
            captured: Instant::now(),
            msg_id: None,
            arrived: None,
            start: None,
            residual: None,
            text_at: Rc::new(Cell::new(None)),
            row_at: Rc::new(Cell::new(None)),
        }
    }

    /// Too late to start (`StartDeadline`): the message just appears.
    pub(super) fn late(&self) -> bool {
        self.msg_id.is_none() && self.captured.elapsed() + DURATION > GIVE_UP
    }

    /// The message `text` came: it flies if it is ours.
    pub(super) fn matches(&self, text: &str) -> bool {
        self.msg_id.is_none() && !self.late() && text.trim() == self.text.trim()
    }

    pub(super) fn arrived(&mut self, id: i32) {
        self.msg_id = Some(id);
        self.arrived = Some(Instant::now());
    }

    fn elapsed_ms(&self) -> f32 {
        self.start.map_or(0., |s| s.elapsed().as_secs_f32() * 1000.)
    }

    pub(super) fn done(&self) -> bool {
        self.start.is_some_and(|s| s.elapsed() >= DURATION)
    }

    /// The list's progress of making room (0 to 1).
    pub(super) fn reveal_progress(&self) -> Option<f32> {
        let start = self.start?;
        Some(rise(
            (start.elapsed().as_secs_f32() / DURATION.as_secs_f32()).min(1.),
        ))
    }
}

impl MainView {
    /// Our message in the history at once, with the clock.
    pub(super) fn echo_sent(
        &mut self,
        peer: PeerKey,
        text: &str,
        entities: &[tdr_data::OutEntity],
        reply: Option<super::ReplyDraft>,
    ) {
        let item = self.echo_item(peer, text, entities, reply);
        self.push_echo(peer, item);
    }

    /// The reply of the field as the local copy shows it.
    pub(super) fn reply_line_for_echo(&self, peer: PeerKey) -> Option<super::ReplyDraft> {
        self.reply_to.get(&peer).cloned()
    }

    /// A voice message or a round video in the history at once, with the
    /// clock and its upload's progress (`FileUploader` of a local message):
    /// the key of its file, whose progress comes as `Update::MediaProgress`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn echo_recorded(
        &mut self,
        peer: PeerKey,
        kind: tdr_data::media::DocKind,
        duration_ms: u64,
        waveform: &[u8],
        side: u32,
        size: usize,
        reply: Option<super::ReplyDraft>,
    ) -> Option<String> {
        if self.thread.is_some() || self.newer_available || self.selected != Some(peer) {
            return None;
        }
        let mut item = self.echo_item(peer, "", &[], reply);
        let view = crate::bridge::recorded_doc_view(
            i64::from(item.id) - (1 << 40),
            kind,
            duration_ms,
            waveform,
            side,
            size,
        );
        let key = match &view {
            tdr_data::media::MediaView::Document { doc, .. } => doc.file().key(),
            _ => return None,
        };
        item.media_view = Some(std::sync::Arc::new(view));
        self.media_ui.uploading.insert(key.clone());
        if kind == tdr_data::media::DocKind::Round {
            // Its file comes as `Update::VideoStream` once encoded.
            self.media_ui
                .videos_asked
                .borrow_mut()
                .insert(key.clone(), 0);
        }
        self.push_echo(peer, item);
        Some(key)
    }

    /// A sticker or a GIF sent from the panel, in the history at once.
    pub(super) fn echo_media(
        &mut self,
        peer: PeerKey,
        caption: &str,
        entities: &[tdr_data::OutEntity],
        view: tdr_data::media::MediaView,
        reply: Option<super::ReplyDraft>,
    ) -> Option<i32> {
        if self.thread.is_some() || self.newer_available || self.selected != Some(peer) {
            return None;
        }
        let mut item = self.echo_item(peer, caption, entities, reply);
        item.media_view = Some(std::sync::Arc::new(view));
        let id = item.id;
        self.push_echo(peer, item);
        Some(id)
    }

    /// The cross on a local copy's upload (`cancelUpload`): the copy goes
    /// away and its file is never sent.
    pub(super) fn cancel_upload(&mut self, peer: PeerKey, msg_id: i32) {
        if self.cancel_media_edit(peer, msg_id) {
            return;
        }
        let Some(at) = self
            .pending_sends
            .iter()
            .position(|(p, item, _)| *p == peer && item.id == msg_id)
        else {
            return;
        };
        let (_, item, _) = self.pending_sends.remove(at);
        let view = item.media_view.as_deref();
        if let Some(key) = view.and_then(crate::bridge::send_files::upload_key) {
            let _ = (self.commands).send(crate::bridge::Command::CancelUpload { key });
        }
        self.forget_upload(&item);
        self.send_files.forget(item.id);
        if self.selected == Some(peer) {
            let list: Vec<_> = self
                .messages
                .iter()
                .filter(|m| m.id != msg_id)
                .cloned()
                .collect();
            self.set_messages(list);
        }
    }

    /// A message was not sent: its local copy goes away, and a text the user wrote
    /// goes back to the field (with its formatting and reply), before whatever was
    /// written there since.
    pub(super) fn send_failed(
        &mut self,
        peer: PeerKey,
        failed: Option<crate::bridge::FailedText>,
        cx: &mut gpui::Context<Self>,
    ) {
        // The copy of this very message: others may still be on their way.
        let shown = failed
            .as_ref()
            .map(|f| crate::bridge::out_text(&f.text, &f.entities).0);
        let at = self
            .pending_sends
            .iter()
            .position(|(p, item, _)| *p == peer && is_copy_of(item, shown.as_deref()));
        let mut reply = None;
        if let Some(at) = at {
            let (_, item, _) = self.pending_sends.remove(at);
            self.forget_upload(&item);
            if self
                .send_flight
                .as_ref()
                .is_some_and(|f| f.msg_id == Some(item.id))
            {
                self.send_flight = None;
            }
            if self.selected == Some(peer) {
                let list: Vec<_> = self
                    .messages
                    .iter()
                    .filter(|m| m.id != item.id)
                    .cloned()
                    .collect();
                self.set_messages(list);
            }
            reply = item.reply;
        }
        if let Some(failed) = failed.filter(|f| f.typed) {
            self.text_back(peer, failed, reply, cx);
        }
    }

    /// A text that was not sent goes back to the field.
    pub(super) fn text_back(
        &mut self,
        peer: PeerKey,
        failed: crate::bridge::FailedText,
        reply: Option<crate::bridge::ReplyLine>,
        cx: &mut gpui::Context<Self>,
    ) {
        let open = self.selected == Some(peer);
        let (now, now_tags) = if let Some(e) = self.editing.as_ref().filter(|_| open) {
            e.draft.clone()
        } else if open {
            let input = self.input.read(cx);
            (input.text(), input.tags())
        } else {
            let text = self.draft_of(peer).unwrap_or_default();
            let tags = self.tags_of(peer, &text);
            (text, tags)
        };
        let tags = super::ai_compose::field_tags(&failed.text, &failed.entities);
        let (text, tags) = put_before(failed.text, tags, &now, now_tags);
        if let Some(reply) = reply {
            self.reply_to
                .entry(peer)
                .or_insert_with(|| super::ReplyDraft {
                    msg_id: reply.msg_id,
                    name: reply.name,
                    text: super::FieldLine::plain(reply.text),
                    quote: None,
                });
        }
        self.drafts.insert(peer, Some(text.clone()));
        self.draft_tags.insert(peer, (text.clone(), tags.clone()));
        if open {
            self.draft_generation += 1;
            self.draft_dirty_since = None;
            self.set_draft_text(text.clone(), tags, cx);
        }
        let _ = self.commands.send(crate::bridge::Command::SaveDraft {
            peer,
            text,
            cloud: true,
        });
        cx.notify();
    }

    fn push_echo(&mut self, peer: PeerKey, item: crate::bridge::MessageItem) {
        self.push_echoes(peer, vec![item]);
    }

    /// Several at once: they slide in together.
    pub(super) fn push_echoes(&mut self, peer: PeerKey, items: Vec<crate::bridge::MessageItem>) {
        let now = Instant::now();
        self.pending_sends
            .extend(items.iter().map(|item| (peer, item.clone(), now)));
        let mut list = self.messages.clone();
        list.extend(items);
        self.set_messages(list);
    }

    /// Local copies go away: their messages were not sent.
    pub(super) fn drop_echoes(&mut self, peer: PeerKey, ids: &[i32]) {
        let mut gone = Vec::new();
        self.pending_sends.retain(|(p, item, _)| {
            let drop = *p == peer && ids.contains(&item.id);
            if drop {
                gone.push(item.clone());
            }
            !drop
        });
        for item in &gone {
            self.forget_upload(item);
        }
        if self.selected == Some(peer) && !gone.is_empty() {
            let mut list = self.messages.clone();
            list.retain(|m| !ids.contains(&m.id));
            self.set_messages(list);
        }
    }

    pub(super) fn echo_item(
        &mut self,
        peer: PeerKey,
        text: &str,
        entities: &[tdr_data::OutEntity],
        reply: Option<super::ReplyDraft>,
    ) -> crate::bridge::MessageItem {
        let author = self
            .messages
            .iter()
            .rev()
            .find(|m| m.out)
            .map(|m| m.author.clone())
            .unwrap_or(crate::bridge::Author {
                key: None,
                initials: String::new(),
                color: 0,
                photo: None,
                verification: None,
                badge: crate::bridge::PeerBadge::None,
            });
        let reply = reply.map(|r| crate::bridge::ReplyLine {
            peer,
            msg_id: r.msg_id,
            color: self
                .messages
                .iter()
                .find(|m| m.id == r.msg_id)
                .map(|m| m.author.color),
            name: r.name,
            text: r.text.reply_text(),
            quote: r.quote.is_some(),
            image: None,
            type_icon: None,
            accent: 0,
            custom: Vec::new(),
            missing: false,
            multiline: false,
            peer_icon: None,
            group: None,
        });
        let id = self.next_local_id;
        self.next_local_id -= 1;
        crate::bridge::local_echo(id, text, entities, author, reply)
    }

    /// The history as the data thread sent it, with our messages it does not
    /// have yet at its end; one that came takes the place of its copy (and
    /// of its flight).
    pub(super) fn merge_pending(
        &mut self,
        peer: PeerKey,
        mut list: Vec<crate::bridge::MessageItem>,
    ) -> Vec<crate::bridge::MessageItem> {
        if self.pending_sends.is_empty() {
            return list;
        }
        let known: std::collections::HashSet<i32> = self.messages.iter().map(|m| m.id).collect();
        let mut used = std::collections::HashSet::new();
        let mut keep = Vec::new();
        for (p, item, at) in std::mem::take(&mut self.pending_sends) {
            if p != peer {
                keep.push((p, item, at));
                continue;
            }
            // A file's message is told by the server's answer.
            let file = self.send_files.echo(item.id);
            let real = (list.iter())
                .find(|m| {
                    if let Some(sent) = file {
                        return sent == Some(m.id);
                    }
                    m.out
                        && m.id > 0
                        && !known.contains(&m.id)
                        && !used.contains(&m.id)
                        && m.text == item.text
                        && same_kind(m, &item)
                })
                .map(|m| m.id);
            match real {
                Some(real) => {
                    used.insert(real);
                    let came = list.iter().find(|m| m.id == real);
                    let views = came
                        .and_then(|m| m.media_view.clone())
                        .zip(item.media_view.clone());
                    if let Some((real, ours)) = views.filter(|_| file.is_some()) {
                        self.take_picture(&ours, &real);
                    }
                    self.send_files.forget(item.id);
                    self.forget_upload(&item);
                    if let Some(f) = &mut self.send_flight
                        && f.msg_id == Some(item.id)
                    {
                        f.msg_id = Some(real);
                    }
                    if let Some(f) = &mut self.media_flight
                        && f.msg_id == item.id
                    {
                        f.msg_id = real;
                    }
                    // Its slot keeps growing under the new id.
                    if let Some(reveal) = &mut self.item_reveal {
                        for id in &mut reveal.ids {
                            if *id == item.id {
                                *id = real;
                            }
                        }
                    }
                    let mut heights = self.reveal_heights.borrow_mut();
                    if let Some(h) = heights.remove(&item.id) {
                        heights.insert(real, h);
                    }
                }
                // Given up after a while (the server's copy came changed); a
                // file may upload for longer.
                None if at.elapsed() > Duration::from_secs(60) && item.media_view.is_none() => {}
                // (Files of the "Send files" box end with an answer.)
                None if at.elapsed() > Duration::from_secs(600) && file.is_none() => {
                    self.forget_upload(&item);
                }
                None => {
                    // One that failed keeps its place among the newer ones.
                    let after = |m: &crate::bridge::MessageItem| m.date <= item.date;
                    let place = if self.send_files.failed(item.id) {
                        list.iter().rposition(after).map_or(0, |i| i + 1)
                    } else {
                        list.len()
                    };
                    list.insert(place, item.clone());
                    keep.push((p, item, at));
                }
            }
        }
        self.pending_sends = keep;
        list
    }

    /// The flight's id while the list leaves its message out.
    pub(super) fn flying_id(&self) -> Option<i32> {
        self.send_flight.as_ref().and_then(|f| f.msg_id)
    }

    /// One frame: drops a flight that is over or never came.
    pub(super) fn step_send_flight(&mut self, window: &mut Window) {
        let Some(flight) = &mut self.send_flight else {
            return;
        };
        // Its text can't be drawn (large emoji, another chat opened meanwhile):
        // the message just appears (`MessageSendingTextFlight::Refused`).
        let refused = flight.start.is_none()
            && (flight.arrived).is_some_and(|a| a.elapsed() > Duration::from_millis(300));
        if flight.done() || refused || (flight.msg_id.is_none() && flight.late()) {
            self.send_flight = None;
            return;
        }
        window.request_animation_frame();
    }

    /// The flying copy over the chat: the field's text, then the message.
    pub(super) fn render_send_flight(
        &mut self,
        // Where the element holding this one stands in the window.
        origin: Point<Pixels>,
        window: &Window,
        view: &WeakEntity<Self>,
    ) -> Option<AnyElement> {
        let p = self.palette();
        let flight = self.send_flight.as_ref()?;
        let font = scale::font(13.);
        let (text, width, from) = (flight.text.clone(), flight.width, flight.from);
        let source = move |opacity: f32| {
            div()
                .w(gpui::px(width.max(1.)))
                .text_size(font.size)
                .line_height(font.line_height())
                .text_color(c(p.history_text_out_fg))
                .opacity(opacity)
                .child(text.clone())
        };
        let Some(id) = flight.msg_id else {
            // Not here yet: the text stays where it was typed.
            return Some(
                deferred(
                    source(1.)
                        .absolute()
                        .left(from.x - origin.x)
                        .top(from.y - origin.y),
                )
                .into_any_element(),
            );
        };
        let ix = self.messages.iter().position(|m| m.id == id)?;
        // `globalLiveTopLeft` clamped into the list (`clampedTarget`).
        let viewport = self.messages_state.viewport_bounds();
        // Its place (`clampedTarget`): the list stays at its end while it
        // makes room, so the message ends `historyPaddingBottom` over the
        // list's bottom, its whole height up (measured in its slot).
        let natural = (self.reveal_heights.borrow().get(&id).copied())
            .or_else(|| flight.row_at.get().map(|b| f32::from(b.size.height)))
            .filter(|h| *h > 0.);
        let height = natural.unwrap_or(0.);
        let target = (
            f32::from(viewport.left()),
            (f32::from(viewport.bottom()) - height - scale::lg(PADDING_BOTTOM))
                .max(f32::from(viewport.top())),
        );
        let flight = self.send_flight.as_mut()?;
        let offset = match (flight.text_at.get(), flight.row_at.get()) {
            (Some(t), Some(r)) => Some((f32::from(t.x - r.origin.x), f32::from(t.y - r.origin.y))),
            _ => None,
        };
        if flight.residual.is_none()
            && let (Some((dx, dy)), Some(_)) = (offset, natural)
        {
            flight.residual = Some((
                f32::from(from.x) - dx - target.0,
                f32::from(from.y) - dy - target.1,
            ));
            flight.start = Some(Instant::now());
        }
        let elapsed = flight.elapsed_ms();
        let (rx, ry) = flight.residual.unwrap_or((0., 0.));
        let slide = 1. - crate::anim::ease_out_quint((elapsed / SLIDE).min(1.));
        let up = 1. - rise((elapsed / DURATION.as_millis() as f32).min(1.));
        // Never `anchored`: it moves what doesn't fit into the window, and the row
        // starts partly under its bottom edge or left of it.
        let left = gpui::px(target.0 + rx * slide) - origin.x;
        let top = gpui::px(target.1 + ry * up) - origin.y;
        let ready = flight.residual.is_some();
        let mix = if flight.residual.is_some() {
            (elapsed / FADE).min(1.)
        } else {
            0.
        };
        let (text_at, row_at) = (flight.text_at.clone(), flight.row_at.clone());
        let text_offset = offset.unwrap_or((0., 0.));
        let pane = PaneRef {
            peer: self.selected,
            messages: &self.messages,
            unread_bar: None,
            highlight: None,
            live: false,
            page: None,
            thread_root: self.thread.as_ref().and_then(|t| t.root),
        };
        self.flight_text_at.replace(Some(text_at));
        let message = self.render_message_in(pane, ix, window, view);
        self.flight_text_at.replace(None);
        let width = f32::from(viewport.size.width);
        Some(
            deferred(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    // Until the row is measured the text stays where it was typed.
                    .children((!ready).then(|| {
                        source(1.)
                            .absolute()
                            .left(from.x - origin.x)
                            .top(from.y - origin.y)
                    }))
                    .child(
                        div()
                            .absolute()
                            .left(left)
                            .top(top)
                            .w(gpui::px(width))
                            .child(
                                canvas(
                                    move |bounds, _, _| row_at.set(Some(bounds)),
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .size_full(),
                            )
                            // Not measured yet: drawn unseen for its text's place.
                            .child(div().opacity(mix.max(0.001)).child(message))
                            .children((ready && mix < 1.).then(|| {
                                div()
                                    .absolute()
                                    .left(gpui::px(text_offset.0))
                                    .top(gpui::px(text_offset.1))
                                    .child(source(1. - mix))
                            })),
                    ),
            )
            .into_any_element(),
        )
    }
}

/// Wraps a message's text so the flight learns where it is drawn.
pub(super) fn mark_text(text: AnyElement, at: Rc<Cell<Option<Point<Pixels>>>>) -> AnyElement {
    div()
        .relative()
        .child(
            canvas(
                move |bounds, _, _| at.set(Some(bounds.origin)),
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        )
        .child(text)
        .into_any_element()
}

/// Whether the server's message can be our local copy: both text, or both a
/// document of the same kind.
fn same_kind(real: &crate::bridge::MessageItem, echo: &crate::bridge::MessageItem) -> bool {
    use tdr_data::media::MediaView as V;
    match (real.media_view.as_deref(), echo.media_view.as_deref()) {
        (_, None) => true,
        (Some(V::Document { doc: a, .. }), Some(V::Document { doc: b, .. })) => a.kind == b.kind,
        (Some(V::Dice { emoji: a, .. }), Some(V::Dice { emoji: b, .. })) => a == b,
        _ => false,
    }
}

/// Whether `item` is the local copy of the message that failed: a text (as shown), or
/// a recording (`None`).
fn is_copy_of(item: &crate::bridge::MessageItem, text: Option<&str>) -> bool {
    match text {
        Some(text) => item.media_view.is_none() && item.text == text,
        None => item.media_view.is_some(),
    }
}

/// A text that comes back to the field: on its own lines before what is there now.
fn put_before(
    text: String,
    mut tags: Vec<TagSpan>,
    now: &str,
    now_tags: Vec<TagSpan>,
) -> (String, Vec<TagSpan>) {
    if now.trim().is_empty() {
        return (text, tags);
    }
    let shift = text.len() + 1;
    tags.extend(now_tags.into_iter().map(|t| TagSpan {
        range: t.range.start + shift..t.range.end + shift,
        tag: t.tag,
    }));
    (format!("{text}\n{now}"), tags)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text_input::Tag;

    fn bold(range: std::ops::Range<usize>) -> TagSpan {
        TagSpan {
            range,
            tag: Tag::Bold,
        }
    }

    #[test]
    fn a_failed_text_returns_to_an_empty_field() {
        let (text, tags) = put_before("Привет".into(), vec![bold(0..12)], " ", Vec::new());
        assert_eq!(text, "Привет");
        assert_eq!(tags.len(), 1);
        assert_eq!(tags[0].range, 0..12);
    }

    #[test]
    fn a_failed_text_keeps_what_was_written_since() {
        let (text, tags) = put_before("one".into(), vec![bold(0..3)], "two", vec![bold(0..3)]);
        assert_eq!(text, "one\ntwo");
        let shown: Vec<&str> = tags.iter().map(|t| &text[t.range.clone()]).collect();
        assert_eq!(shown, ["one", "two"]);
    }

    #[test]
    fn the_failed_copy_is_found_by_its_text() {
        let author = crate::bridge::Author {
            key: None,
            initials: String::new(),
            color: 0,
            photo: None,
            verification: None,
            badge: crate::bridge::PeerBadge::None,
        };
        let item = crate::bridge::local_echo(-1, "one", &[], author, None);
        assert!(is_copy_of(&item, Some("one")));
        assert!(!is_copy_of(&item, Some("two")));
        assert!(!is_copy_of(&item, None));
    }
}
