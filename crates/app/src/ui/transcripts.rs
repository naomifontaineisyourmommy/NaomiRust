//! Voice messages as text (`Api::Transcribes`, `TranscribeButton`): the text
//! under the waveform in the same bubble, selectable and copied like any
//! message text (it stands in the message's text, before its caption), the
//! button's running outline while it is made, and with the local recognizer
//! the dictation glow around the bubble (`DictationGlow`'s gradient fallback)
//! with "Transcribing...." until the text comes. Round
//! videos get it too: the glow around the circle, then, with the first words,
//! the look of a voice message (`Document`'s `_transcribedRound`).

use std::time::{Duration, Instant};

use gpui::{BoxShadow, Hsla, point};
use tdr_data::tdr_storage::PeerKey;

use super::MainView;
use crate::bridge::{Command, MessageItem, TranscriptState};
use crate::rich_text::TextEntity;

/// A voice message's transcription in this session.
pub(super) struct Transcript {
    pub state: TranscriptState,
    /// Shown under the waveform (the button collapses it).
    pub shown: bool,
    /// On this computer (the glow), not by the server.
    pub local: bool,
    pub started: Instant,
    /// The message's own text and entities, kept to put after the text.
    caption: Option<(String, Vec<TextEntity>)>,
}

impl Transcript {
    pub(super) fn running(&self) -> bool {
        matches!(self.state, TranscriptState::Partial(_))
    }
}

/// `kAnimationDuration`-like pace of the dots: one more every 350 ms.
const DOTS_STEP: Duration = Duration::from_millis(350);
/// The glow comes in like `DictationGlow`'s appearance (380 ms).
const GLOW_IN: f32 = 0.38;

impl MainView {
    /// `TranscribeButton::hasLock`, only when it is certain: the server
    /// transcribes (not ours), no Premium, the week's free ones known to be
    /// used up and their refresh still ahead, and not a supergroup (a boosted
    /// one transcribes for free, `Transcribes::freeFor`, and its level is not
    /// known here).
    pub(super) fn transcribe_locked(&self, peer: PeerKey) -> bool {
        if crate::speech::voice_on_device() || self.reactions_ui.premium {
            return false;
        }
        let supergroup = peer.kind == tdr_data::tdr_storage::PeerKind::Channel;
        !supergroup
            && self
                .trials_over
                .is_some_and(|until| until > chrono::Utc::now().timestamp())
    }

    /// `Update::TranscribeTrials`: none left locks the button until their
    /// refresh; some left: `ShowTrialTranscribesToast`.
    pub(super) fn trials_came(&mut self, left: Option<i32>, until: i64) {
        match left {
            Some(0) => self.trials_over = Some(until),
            Some(n) => {
                self.trials_over = None;
                let date = crate::bridge::trials_date(until);
                let text = if n == 1 {
                    format!("You have 1 free transcription left until {date}.")
                } else {
                    format!("You have {n} free transcriptions left until {date}.")
                };
                self.show_toast(&text, None);
            }
            None => self.trials_over = None,
        }
    }

    /// The button: asks for the text, or shows / hides what came.
    pub(super) fn toggle_transcript(&mut self, peer: PeerKey, msg_id: i32) {
        let local = crate::speech::voice_on_device();
        let locked = self.transcribe_locked(peer);
        match self.transcripts.get_mut(&(peer, msg_id)) {
            // A local one going on, or one that heard nothing, is forgotten
            // (`Transcribes::toggle`).
            Some(t)
                if t.local
                    && (t.running()
                        || matches!(&t.state, TranscriptState::Done(text) if text.trim().is_empty())) =>
            {
                crate::transcribe::stop((peer, msg_id));
                self.forget_transcript((peer, msg_id));
            }
            Some(t) if t.running() => return,
            Some(t) if matches!(t.state, TranscriptState::Done(_)) => t.shown = !t.shown,
            // Locked: the reason, nothing asked.
            _ if locked => {
                let until = self.trials_over.unwrap_or(0);
                let (text, date, link) = crate::bridge::trials_over_text(until);
                self.show_premium_toast(&text, Some(date), link, 4000.);
                return;
            }
            _ => {
                self.transcripts.insert(
                    (peer, msg_id),
                    Transcript {
                        state: TranscriptState::Partial(String::new()),
                        shown: true,
                        local,
                        started: Instant::now(),
                        caption: None,
                    },
                );
                let _ = self.commands.send(Command::Transcribe {
                    peer,
                    msg_id,
                    local,
                    refreshed: false,
                });
            }
        }
        self.refresh_transcripts();
    }

    /// `Update::Transcript`.
    pub(super) fn transcript_came(&mut self, peer: PeerKey, msg_id: i32, state: TranscriptState) {
        let Some(t) = self.transcripts.get_mut(&(peer, msg_id)) else {
            return;
        };
        match state {
            TranscriptState::Stopped => self.forget_transcript((peer, msg_id)),
            // `ShowDictationSettings`.
            TranscriptState::Unavailable => {
                self.forget_transcript((peer, msg_id));
                self.open_transcription_box();
            }
            state => t.state = state,
        }
        if self.selected == Some(peer) {
            self.refresh_transcripts();
        }
    }

    /// The transcription of a message of the open chat.
    pub(super) fn transcript_of(&self, msg_id: i32) -> Option<&Transcript> {
        self.transcripts.get(&(self.selected?, msg_id))
    }

    /// The message with its own text: the shown list has a transcription in it.
    pub(super) fn own_text(&self, item: &MessageItem) -> MessageItem {
        let mut own = item.clone();
        if let Some((text, entities)) = self.transcript_of(item.id).and_then(|t| t.caption.clone())
        {
            own.text = text;
            own.entities = entities;
        }
        own
    }

    /// `Transcribes::setOnDevice`: texts made the other way are forgotten
    /// (round videos keep theirs).
    pub(super) fn transcription_route_changed(&mut self) {
        let on_device = crate::speech::voice_on_device();
        let rounds = self.round_messages();
        let forgotten: Vec<_> = self
            .transcripts
            .iter()
            .filter(|(k, t)| t.local != on_device && !rounds.contains(k))
            .map(|(k, _)| *k)
            .collect();
        for key in forgotten {
            if self.transcripts.get(&key).is_some_and(|t| t.local) {
                crate::transcribe::stop(key);
            }
            self.forget_transcript(key);
        }
        self.refresh_transcripts();
    }

    /// `Transcribes::forget`: the message gets its own text back (the
    /// shown list holds the transcription in it, and a later transcription
    /// would take that for the caption and repeat it).
    fn forget_transcript(&mut self, key: (PeerKey, i32)) {
        let Some(t) = self.transcripts.remove(&key) else {
            return;
        };
        if self.selected != Some(key.0) {
            return;
        }
        if let Some((text, entities)) = t.caption {
            let mut list = self.messages.clone();
            if let Some(item) = list.iter_mut().find(|m| m.id == key.1) {
                item.text = text;
                item.entities = entities;
                self.update_list(list);
            }
        }
    }

    /// The round videos among the open chat's messages.
    fn round_messages(&self) -> Vec<(PeerKey, i32)> {
        let Some(peer) = self.selected else {
            return Vec::new();
        };
        self.messages
            .iter()
            .filter(|item| {
                matches!(
                    item.media_view.as_deref(),
                    Some(tdr_data::media::MediaView::Document { doc, .. })
                        if doc.kind == tdr_data::media::DocKind::Round
                )
            })
            .map(|item| (peer, item.id))
            .collect()
    }

    /// The messages as the list shows them, transcriptions put in their text
    /// (`raw`: just as the data thread sent them).
    pub(super) fn apply_transcripts(&mut self, list: &mut [MessageItem], raw: bool) {
        let Some(peer) = self.selected else { return };
        if self.transcripts.is_empty() || self.thread.is_some() {
            return;
        }
        let mut running = false;
        for item in list.iter_mut() {
            let Some(t) = self.transcripts.get_mut(&(peer, item.id)) else {
                continue;
            };
            if raw || t.caption.is_none() {
                t.caption = Some((item.text.clone(), item.entities.clone()));
            }
            let (caption, entities) = t.caption.clone().unwrap_or_default();
            running |= t.running();
            // A round video shows nothing until the first words: it turns
            // into a voice message's look then (`media_plan`).
            let round = matches!(
                item.media_view.as_deref(),
                Some(tdr_data::media::MediaView::Document { doc, .. })
                    if doc.kind == tdr_data::media::DocKind::Round
            );
            // Notes about the text are italic (`tr::italic`).
            let mut italic = false;
            let shown = match &t.state {
                _ if !t.shown => None,
                TranscriptState::Stopped | TranscriptState::Unavailable => None,
                TranscriptState::Partial(text) if round && text.is_empty() => None,
                TranscriptState::Done(text) if text.trim().is_empty() => {
                    italic = true;
                    Some("No words recognized.".to_string())
                }
                TranscriptState::Done(text) => Some(text.clone()),
                TranscriptState::Failed(e) => {
                    italic = true;
                    Some(e.clone())
                }
                TranscriptState::Partial(text) => {
                    let n = 1 + (t.started.elapsed().as_millis() / DOTS_STEP.as_millis()) % 4;
                    let dots = ".".repeat(n as usize);
                    Some(if !text.is_empty() {
                        format!("{text} {dots}")
                    } else {
                        format!("Transcribing{dots}")
                    })
                }
            };
            let note = |text: &str| {
                italic.then_some(TextEntity {
                    range: 0..text.len(),
                    kind: crate::rich_text::Kind::Italic,
                })
            };
            match shown {
                Some(text) if caption.is_empty() => {
                    item.entities = note(&text).into_iter().collect();
                    item.text = text;
                }
                Some(text) => {
                    let head = format!("{text}\n\n");
                    let shift = head.len();
                    let mut list: Vec<_> = note(&text).into_iter().collect();
                    list.extend(entities.into_iter().map(|mut e| {
                        e.range = e.range.start + shift..e.range.end + shift;
                        e
                    }));
                    item.text = head + &caption;
                    item.entities = list;
                }
                None => {
                    item.text = caption;
                    item.entities = entities;
                }
            }
        }
        if running {
            // The dots move on.
            crate::repaint::at(Instant::now() + DOTS_STEP / 2);
        }
    }

    /// The shown messages again after a transcription changed.
    pub(super) fn refresh_transcripts(&mut self) {
        let mut list = self.messages.clone();
        self.apply_transcripts(&mut list, false);
        if list != self.messages {
            self.update_list(list);
        }
    }

    /// Each frame while text is being made: the dots.
    pub(super) fn step_transcripts(&mut self) {
        let Some(peer) = self.selected else { return };
        let running = self
            .transcripts
            .iter()
            .any(|(k, t)| k.0 == peer && t.running() && t.shown);
        if running {
            self.refresh_transcripts();
        }
    }

    /// `DictationGlow`'s fallback around a voice message the local
    /// recognizer is working on: its three colors as soft lights circling the
    /// bubble (`time * 40°/s` in the original, faster here to read as alive),
    /// fading in like the field's glow.
    pub(super) fn transcript_glow(&self, msg_id: i32) -> Option<(Vec<BoxShadow>, Hsla)> {
        if !crate::app_settings::transcript_glow() {
            return None;
        }
        let t = self.transcript_of(msg_id)?;
        if !t.local || !t.running() || !t.shown {
            return None;
        }
        crate::repaint::at(Instant::now() + Duration::from_millis(33));
        let p = self.palette();
        let bg = gpui::rgba(p.window_bg.rgba());
        let dark = 0.299 * bg.r + 0.587 * bg.g + 0.114 * bg.b < 0.5;
        let colors: [(f32, f32, f32); 3] = if dark {
            [(0.12, 0.40, 1.00), (0.22, 0.86, 1.00), (0.43, 0.33, 1.00)]
        } else {
            [(0.18, 0.77, 0.78), (0.24, 0.79, 0.63), (0.31, 0.70, 0.94)]
        };
        let age = t.started.elapsed().as_secs_f32();
        let appear = crate::anim::cubic_bezier((0.22, 0.61), (0.36, 1.), (age / GLOW_IN).min(1.));
        let turn = age * 1.6;
        let reach = crate::scale::lg(4.);
        // Barely there: far dimmer than the field's glow in the original
        // (asked by the user; the smart dictation's field glow is to match).
        let alpha = if dark { 0.13 } else { 0.10 } * appear;
        let shadows = colors
            .iter()
            .enumerate()
            .map(|(k, &(r, g, b))| {
                let a = turn + k as f32 * std::f32::consts::TAU / 3.;
                BoxShadow {
                    color: gpui::Rgba { r, g, b, a: alpha }.into(),
                    offset: point(gpui::px(reach * a.cos()), gpui::px(reach * a.sin())),
                    blur_radius: gpui::px(crate::scale::lg(12.)),
                    spread_radius: gpui::px(crate::scale::lg(1.)),
                }
            })
            .collect();
        // The rim: the three colors flowing into each other.
        let phase = (turn / std::f32::consts::TAU).fract() * 3.;
        let (i, f) = (phase.floor() as usize % 3, phase.fract());
        let (a, b) = (colors[i], colors[(i + 1) % 3]);
        let rim = gpui::Rgba {
            r: a.0 + (b.0 - a.0) * f,
            g: a.1 + (b.1 - a.1) * f,
            b: a.2 + (b.2 - a.2) * f,
            a: 0.28 * appear,
        };
        Some((shadows, rim.into()))
    }
}

/// The glow's rim around a bubble. With a tail (`tail_right`: the tail's side)
/// the rim fades out towards the tail's square corner instead of skipping the
/// tail, which is a separate image the rim can't follow.
pub(super) fn glow_rim(
    rim: Hsla,
    radii: gpui::Corners<gpui::Pixels>,
    tail_right: Option<bool>,
) -> impl gpui::IntoElement {
    use gpui::{Bounds, ContentMask, Edges, Styled, linear_color_stop, linear_gradient, px, size};
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let bw = px(crate::scale::lg(1.5));
            let full = |window: &mut gpui::Window| {
                window.paint_quad(gpui::quad(
                    bounds,
                    radii,
                    gpui::transparent_black(),
                    Edges::all(bw),
                    rim,
                    gpui::BorderStyle::Solid,
                ));
            };
            let Some(right) = tail_right else {
                full(window);
                return;
            };
            let (o, w, h) = (bounds.origin, bounds.size.width, bounds.size.height);
            // The square corner's straight edges, each up to the far corner's arc.
            let top_r = if right {
                radii.top_right
            } else {
                radii.top_left
            };
            let side_r = if right {
                radii.bottom_left
            } else {
                radii.bottom_right
            };
            let reach = px(crate::scale::lg(48.));
            let fv = reach.min(h - top_r).max(px(0.));
            let fh = reach.min(w - side_r).max(px(0.));
            let above = Bounds::new(o, size(w, h - fv));
            let beside = Bounds::new(
                point(if right { o.x } else { o.x + fh }, o.y + h - fv),
                size(w - fh, fv),
            );
            for mask in [above, beside] {
                window.with_content_mask(Some(ContentMask { bounds: mask }), full);
            }
            let clear = Hsla { a: 0., ..rim };
            // Along the bottom: towards the corner (left or right) it clears.
            let bottom_x = if right { o.x + w - fh } else { o.x };
            let (from, to) = if right { (rim, clear) } else { (clear, rim) };
            window.paint_quad(gpui::fill(
                Bounds::new(point(bottom_x, o.y + h - bw), size(fh, bw)),
                linear_gradient(90., linear_color_stop(from, 0.), linear_color_stop(to, 1.)),
            ));
            // Down the side: clears towards the bottom.
            let side_x = if right { o.x + w - bw } else { o.x };
            window.paint_quad(gpui::fill(
                Bounds::new(point(side_x, o.y + h - fv), size(bw, fv)),
                linear_gradient(
                    180.,
                    linear_color_stop(rim, 0.),
                    linear_color_stop(clear, 1.),
                ),
            ));
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}
