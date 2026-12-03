//! Voice messages as text (`Api::Transcribes`, `TranscribeButton`): the text
//! under the waveform in the same bubble, selectable and copied like any
//! message text (it stands in the message's text, before its caption), the
//! button's running outline while it is made, and with the local recognizer
//! the dictation glow around the bubble (`DictationGlow`'s gradient fallback)
//! with "Local offline voice transcription...." until the text comes.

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
        if crate::app_settings::local_transcription() || self.reactions_ui.premium {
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
        let local = crate::app_settings::local_transcription();
        let locked = self.transcribe_locked(peer);
        match self.transcripts.get_mut(&(peer, msg_id)) {
            Some(t) if t.running() => return,
            Some(t) if matches!(t.state, TranscriptState::Done(_)) => t.shown = !t.shown,
            // Locked: the reason, nothing asked.
            _ if locked => {
                let until = self.trials_over.unwrap_or(0);
                self.show_toast(&crate::bridge::trials_over_text(until), None);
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
        t.state = state;
        if self.selected == Some(peer) {
            self.refresh_transcripts();
        }
    }

    /// The transcription of a message of the open chat.
    pub(super) fn transcript_of(&self, msg_id: i32) -> Option<&Transcript> {
        self.transcripts.get(&(self.selected?, msg_id))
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
            let shown = match &t.state {
                _ if !t.shown => None,
                TranscriptState::Done(text) if text.trim().is_empty() => {
                    Some("No speech recognized.".to_string())
                }
                TranscriptState::Done(text) => Some(text.clone()),
                TranscriptState::Failed(e) => Some(e.clone()),
                TranscriptState::Partial(text) => {
                    let n = 1 + (t.started.elapsed().as_millis() / DOTS_STEP.as_millis()) % 4;
                    let dots = ".".repeat(n as usize);
                    Some(if !text.is_empty() {
                        format!("{text} {dots}")
                    } else if t.local {
                        format!("Local offline voice transcription{dots}")
                    } else {
                        format!("Transcribing{dots}")
                    })
                }
            };
            match shown {
                Some(text) if caption.is_empty() => {
                    item.text = text;
                    item.entities = Vec::new();
                }
                Some(text) => {
                    let head = format!("{text}\n\n");
                    let shift = head.len();
                    item.text = head + &caption;
                    item.entities = entities
                        .into_iter()
                        .map(|mut e| {
                            e.range = e.range.start + shift..e.range.end + shift;
                            e
                        })
                        .collect();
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
        let reach = crate::scale::lg(5.);
        // Half as bright as the field's glow in the original (asked by the
        // user; the smart dictation's field glow is to match).
        let alpha = if dark { 0.375 } else { 0.275 } * appear;
        let shadows = colors
            .iter()
            .enumerate()
            .map(|(k, &(r, g, b))| {
                let a = turn + k as f32 * std::f32::consts::TAU / 3.;
                BoxShadow {
                    color: gpui::Rgba { r, g, b, a: alpha }.into(),
                    offset: point(gpui::px(reach * a.cos()), gpui::px(reach * a.sin())),
                    blur_radius: gpui::px(crate::scale::lg(14.)),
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
            a: 0.45 * appear,
        };
        Some((shadows, rim.into()))
    }
}
