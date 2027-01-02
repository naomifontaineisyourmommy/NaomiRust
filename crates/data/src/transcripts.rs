//! Texts of voice messages made by the server.

use super::*;

/// `meta`: until when this account has no free transcriptions left (it got
/// `trial_remains_num` 0 or `FLOOD_WAIT_X` for one): the button's lock.
pub const TRANSCRIBE_TRIALS_OVER_KEY: &str = "transcribe_trials_over";

/// A server transcription's answer (`messages.transcribedAudio`).
#[derive(Debug, Clone)]
pub struct Transcribed {
    pub id: i64,
    /// The rest comes as `updateTranscribedAudio`.
    pub pending: bool,
    pub text: String,
    /// Without Premium: free ones left and until when (`trial_remains_*`).
    pub trial: Option<(i32, i32)>,
}

/// `variant`: who made it ("server", or "local:" and the languages heard).
pub(super) fn transcript_key(peer: PeerKey, id: i32, variant: &str) -> String {
    format!("transcript:{}:{}:{id}:{variant}", peer.kind as i64, peer.id)
}

/// A voice message's text, once transcribed (here or by the server).
pub fn cached_transcript(store: &Storage, peer: PeerKey, id: i32, variant: &str) -> Option<String> {
    let raw = store.meta(&transcript_key(peer, id, variant)).ok()??;
    String::from_utf8(raw).ok()
}

impl Sync {
    /// Keeps a voice message's text for the next time it is asked for.
    pub fn save_transcript(
        &mut self,
        peer: PeerKey,
        id: i32,
        variant: &str,
        text: &str,
    ) -> Result<()> {
        let key = transcript_key(peer, id, variant);
        self.store.write(|w| w.set_meta(&key, text.as_bytes()))?;
        Ok(())
    }

    /// `messages.transcribeAudio`: the server's text of a voice message
    /// (Premium, or a trial): its transcription id, still pending (the rest
    /// comes as `updateTranscribedAudio`), the text so far.
    pub async fn transcribe_audio(&mut self, peer: PeerKey, id: i32) -> Result<Transcribed> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Err(Error::Unsupported("transcription of this chat"));
        };
        let enums::messages::TranscribedAudio::TranscribedAudio(t) = self
            .client
            .invoke(&functions::messages::TranscribeAudio {
                peer: input,
                msg_id: id,
            })
            .await?;
        Ok(Transcribed {
            id: t.transcription_id,
            pending: t.pending,
            text: t.text,
            trial: t
                .trial_remains_num
                .map(|n| (n, t.trial_remains_until_date.unwrap_or(0))),
        })
    }

    /// Until when the free transcriptions of the week are used up (Unix
    /// time; 0: not known to be): `TRANSCRIBE_TRIALS_OVER_KEY`.
    pub fn set_trials_over(&mut self, until: i64) -> Result<()> {
        self.store
            .write(|w| w.set_meta_i64(TRANSCRIBE_TRIALS_OVER_KEY, until))?;
        Ok(())
    }
}
