//! What stands over an empty chat and how a person can be written to, from the cached
//! full info (`userFull`): a bot's description, a greeting of one's own
//! (`businessIntro`), what is known of somebody new (`peerSettings`).

use tdr_tl::enums;

use crate::describe;
use crate::media::{self, MediaView};

/// `isVerifyCodes`.
pub const VERIFY_CODES_ID: i64 = 489_000;

#[derive(Debug, Clone, Default)]
pub struct Intro {
    pub title: String,
    pub text: String,
    pub sticker: Option<enums::Document>,
}

#[derive(Debug, Clone, Default)]
pub struct About {
    /// "What can this bot do?"
    pub description: String,
    pub media: Option<MediaView>,
    pub intro: Option<Intro>,
    /// Of somebody who is not a contact: the country of the phone number by its ISO
    /// code, the month and the year of the registration.
    pub country: String,
    pub registered: Option<(u32, i32)>,
    pub common_groups: i32,
    pub blocked: bool,
    pub premium_required: bool,
    /// What a message costs.
    pub stars: i64,
    /// Who verified it, in its own words.
    pub verified: Option<String>,
}

/// "07.2024" (`ParseRegistrationDate`).
fn registered(text: &str) -> Option<(u32, i32)> {
    let (month, year) = text.split_once('.')?;
    let (month, year) = (month.parse().ok()?, year.parse().ok()?);
    (1..=12).contains(&month).then_some((month, year))
}

pub fn of_full(raw: &Option<(i32, Vec<u8>)>) -> Option<About> {
    let enums::UserFull::UserFull(f) = describe::parse::<enums::UserFull>(raw)?;
    let enums::PeerSettings::PeerSettings(s) = &f.settings;
    let mut out = About {
        country: s.phone_country.clone().unwrap_or_default(),
        registered: s.registration_month.as_deref().and_then(registered),
        common_groups: f.common_chats_count,
        blocked: f.blocked,
        premium_required: f.contact_require_premium,
        stars: f.send_paid_messages_stars.unwrap_or(0),
        intro: f.business_intro.as_ref().map(|i| {
            let enums::BusinessIntro::BusinessIntro(i) = i;
            Intro {
                title: i.title.clone(),
                text: i.description.clone(),
                sticker: i.sticker.clone(),
            }
        }),
        verified: f.bot_verification.as_ref().map(|v| {
            let enums::BotVerification::BotVerification(v) = v;
            let enums::TextWithEntities::TextWithEntities(t) = &v.description;
            t.text.clone()
        }),
        ..Default::default()
    };
    if let Some(enums::BotInfo::BotInfo(info)) = &f.bot_info {
        out.description = info.description.clone().unwrap_or_default();
        let document = (info.description_document.as_ref())
            .and_then(|d| media::doc_ref(d, false, false, true))
            .map(|doc| MediaView::Document {
                doc,
                spoiler: false,
            });
        let photo = (info.description_photo.as_ref())
            .and_then(media::photo_ref)
            .map(|photo| MediaView::Photo {
                photo,
                spoiler: false,
            });
        out.media = document.or(photo);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::registered;

    #[test]
    fn months() {
        assert_eq!(registered("07.2024"), Some((7, 2024)));
        assert_eq!(registered("13.2024"), None);
        assert_eq!(registered(""), None);
    }
}
