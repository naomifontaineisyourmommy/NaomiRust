//! Stickers that come with the application (`ChatHelpers::GenerateLocalTgsSticker`):
//! known to `custom_emoji` under ids of their own.

use tdr_data::emoji_sets::{EmojiDocument, EmojiFormat};

macro_rules! tgs {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../assets/tdesktop-animations/",
            $name,
            ".tgs"
        ))
    };
}

/// Far from the server's ids.
const FIRST: i64 = -7_300_000;

const LIST: [(&str, &[u8]); 12] = [
    ("winners", tgs!("dice__winners")),
    ("cake", tgs!("demo__cake")),
    ("dice_idle", tgs!("dice__dice_idle")),
    ("dart_idle", tgs!("dice__dart_idle")),
    ("bball_idle", tgs!("dice__bball_idle")),
    ("fball_idle", tgs!("dice__fball_idle")),
    ("slot_back", tgs!("dice__slot_back")),
    ("slot_pull", tgs!("dice__slot_pull")),
    ("slot_0_idle", tgs!("dice__slot_0_idle")),
    ("slot_1_idle", tgs!("dice__slot_1_idle")),
    ("slot_2_idle", tgs!("dice__slot_2_idle")),
    ("starref_link", tgs!("starref_link")),
];

/// The id of the sticker `name`, loaded the first time it is asked for.
pub fn id(name: &str) -> Option<i64> {
    let i = LIST.iter().position(|(own, _)| *own == name)?;
    let id = FIRST - i as i64;
    if crate::custom_emoji::info(id).is_none() {
        let doc = EmojiDocument {
            id,
            access_hash: 0,
            file_reference: Vec::new(),
            dc_id: 0,
            size: LIST[i].1.len() as i64,
            format: EmojiFormat::Tgs,
            alt: String::new(),
            set: None,
            text_color: false,
            free: true,
            sticker: true,
            path: None,
        };
        crate::custom_emoji::loaded(&doc, LIST[i].1.to_vec());
    }
    Some(id)
}
