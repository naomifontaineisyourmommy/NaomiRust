//! The demo: made-up chats, messages and answers.

use super::*;

/// The demo's pictures: a soft two-color gradient with a sun and hills, its
/// colors from `id`.
pub(super) fn demo_picture(id: i64, w: i32, h: i32) -> (Arc<RenderImage>, (u32, u32)) {
    let (w, h) = (w.clamp(16, 1024) as u32, h.clamp(16, 1024) as u32);
    bgra_image(demo_pixels(id, w, h))
}

pub(super) fn demo_pixels(id: i64, w: u32, h: u32) -> image::RgbaImage {
    let palette: [([u8; 3], [u8; 3]); 6] = [
        ([255, 153, 102], [255, 94, 98]),
        ([86, 204, 242], [47, 128, 237]),
        ([168, 224, 99], [86, 171, 47]),
        ([247, 151, 30], [255, 210, 0]),
        ([142, 84, 233], [71, 118, 230]),
        ([238, 156, 167], [255, 221, 225]),
    ];
    let (a, b) = palette[(id.unsigned_abs() % palette.len() as u64) as usize];
    let mut img = image::RgbaImage::new(w, h);
    let (sx, sy, sr) = (w as f32 * 0.7, h as f32 * 0.32, w.min(h) as f32 * 0.14);
    for (x, y, px) in img.enumerate_pixels_mut() {
        let t = (x as f32 / w as f32 * 0.4 + y as f32 / h as f32 * 0.6).clamp(0., 1.);
        let mix = |i: usize| (f32::from(a[i]) * (1. - t) + f32::from(b[i]) * t) as u8;
        let mut c = [mix(0), mix(1), mix(2)];
        let (dx, dy) = (x as f32 - sx, y as f32 - sy);
        if dx * dx + dy * dy < sr * sr {
            c = [255, 244, 214];
        }
        let hill = h as f32 * (0.78 - 0.08 * ((x as f32 / w as f32) * 6.3).sin());
        if y as f32 > hill {
            c = [c[0] / 2, c[1] / 2 + 40, c[2] / 3];
        }
        *px = image::Rgba([c[0], c[1], c[2], 255]);
    }
    img
}

/// The demo's third-party verification icon (a demo custom emoji).
pub(super) const DEMO_VERIFICATION: i64 = DEMO_CUSTOM_EMOJI[2].0;

/// Demo messages with formatting: (outgoing, text, entities).
/// The demo's custom emoji: ids and tdesktop's animations.
pub(super) const DEMO_CUSTOM_EMOJI: [(i64, &str, &[u8]); 4] = [
    (
        9001,
        "👋",
        include_bytes!("../../../../assets/tdesktop-animations/demo__hello_status.tgs"),
    ),
    (
        9002,
        "🎂",
        include_bytes!("../../../../assets/tdesktop-animations/demo__cake.tgs"),
    ),
    (
        9003,
        "💎",
        include_bytes!("../../../../assets/tdesktop-animations/demo__diamond.tgs"),
    ),
    (
        9004,
        "🤖",
        include_bytes!("../../../../assets/tdesktop-animations/demo__robot.tgs"),
    ),
];

/// The demo's installed set: its custom emoji.
pub(super) fn demo_emoji_sets() -> Update {
    let emoji = DEMO_CUSTOM_EMOJI
        .iter()
        .filter_map(|(id, _, _)| match demo_custom_emoji(*id) {
            Some(Update::CustomEmoji { doc, .. }) => Some(doc),
            _ => None,
        })
        .collect::<Vec<_>>();
    let info = |id: i64, title: &str, installed: bool| tdr_data::emoji_sets::SetInfo {
        id,
        access_hash: 0,
        title: title.into(),
        short_name: title.replace(' ', ""),
        count: emoji.len() as i32,
        hash: 0,
        emojis: true,
        archived: false,
        official: false,
        installed,
        text_color: false,
        creator: false,
        thumb_document_id: None,
    };
    let mut stress: Vec<_> = (0..demo_stress_count())
        .filter_map(|k| match demo_custom_emoji(DEMO_STRESS_ID + k) {
            Some(Update::CustomEmoji { doc, .. }) => Some(doc),
            _ => None,
        })
        .collect();
    stress.extend(
        demo_real_ids()
            .into_iter()
            .filter_map(|id| match demo_real_doc(id, false) {
                Some(Update::CustomEmoji { doc, .. }) => Some(doc),
                _ => None,
            }),
    );
    let mut installed = vec![EmojiSet {
        info: info(1, "tdesktop animations @tdesktop", true),
        emoji: emoji.clone(),
    }];
    if !stress.is_empty() {
        installed.push(EmojiSet {
            info: tdr_data::emoji_sets::SetInfo {
                count: stress.len() as i32,
                ..info(3, "Stress", true)
            },
            emoji: stress,
        });
    }
    Update::EmojiSets {
        installed,
        featured: vec![EmojiSet {
            info: info(2, "Featured demo", false),
            emoji,
        }],
    }
}

/// The first id of the stress set (`TDR_DEMO_EMOJI=N`: N more custom emoji
/// for memory and speed checks, the demo animations under other ids).
pub(super) const DEMO_STRESS_ID: i64 = 20_000;

pub(super) fn demo_stress_count() -> i64 {
    std::env::var("TDR_DEMO_EMOJI")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

/// `TDR_DEMO_EMOJI=real`: the custom emoji in the file cache (public sets'
/// animations, read only) as the stress set, for checks with real animations.
pub(super) fn demo_real_cache() -> Option<&'static std::sync::Mutex<FileCache>> {
    static CACHE: std::sync::OnceLock<Option<std::sync::Mutex<FileCache>>> =
        std::sync::OnceLock::new();
    CACHE
        .get_or_init(|| {
            (std::env::var("TDR_DEMO_EMOJI").as_deref() == Ok("real"))
                .then(|| FileCache::open_read_only(crate::data_dir().join("files")).ok())
                .flatten()
                .map(std::sync::Mutex::new)
        })
        .as_ref()
}

pub(super) fn demo_real_doc(id: i64, with_file: bool) -> Option<Update> {
    let mut cache = demo_real_cache()?.lock().unwrap();
    let blob = cache.get(&format!("emoji-doc:{id}")).ok()??;
    let doc = tdr_data::emoji_sets::decode_document(&blob)?;
    let bytes = if with_file {
        cache.get(&format!("emoji-file:{id}")).ok()??
    } else {
        Vec::new()
    };
    Some(Update::CustomEmoji { doc, bytes })
}

pub(super) fn demo_real_ids() -> Vec<i64> {
    let Some(cache) = demo_real_cache() else {
        return Vec::new();
    };
    let keys = cache
        .lock()
        .unwrap()
        .keys("emoji-file:", 5000)
        .unwrap_or_default();
    keys.iter()
        .filter_map(|k| k.strip_prefix("emoji-file:")?.parse().ok())
        .collect()
}

pub(super) fn demo_custom_emoji(id: i64) -> Option<Update> {
    if let Some(update) = demo_real_doc(id, true) {
        return Some(update);
    }
    let (_, alt, bytes) = if (DEMO_STRESS_ID..DEMO_STRESS_ID + demo_stress_count()).contains(&id) {
        &DEMO_CUSTOM_EMOJI[((id - DEMO_STRESS_ID) % DEMO_CUSTOM_EMOJI.len() as i64) as usize]
    } else if stickers::DEMO_STICKERS.contains(&id) {
        &DEMO_CUSTOM_EMOJI[(id % DEMO_CUSTOM_EMOJI.len() as i64) as usize]
    } else {
        DEMO_CUSTOM_EMOJI.iter().find(|e| e.0 == id)?
    };
    Some(Update::CustomEmoji {
        doc: tdr_data::emoji_sets::EmojiDocument {
            id,
            access_hash: 0,
            file_reference: Vec::new(),
            dc_id: 0,
            size: bytes.len() as i64,
            format: tdr_data::emoji_sets::EmojiFormat::Tgs,
            alt: (*alt).into(),
            set: Some((1, 0)),
            text_color: false,
            free: stickers::DEMO_STICKERS.contains(&id) && id % 7 != 3,
            sticker: stickers::DEMO_STICKERS.contains(&id),
            path: None,
        },
        bytes: bytes.to_vec(),
    })
}

pub(super) fn demo_formatted(date: i32) -> Vec<(bool, String, Vec<TextEntity>)> {
    use TextKind as K;
    let build = |parts: &[(&str, &[K])]| {
        let mut text = String::new();
        let mut entities = Vec::new();
        for (part, kinds) in parts {
            let start = text.len();
            text.push_str(part);
            for kind in kinds.iter() {
                entities.push(TextEntity {
                    range: start..text.len(),
                    kind: kind.clone(),
                });
            }
        }
        (text, entities)
    };
    let link = K::Url("https://telegram.org".into());
    let (a, ae) = build(&[
        ("Underlined line", &[K::Underline]),
        ("\n", &[]),
        ("Bold italic struck", &[K::Bold, K::Italic, K::Strike]),
        (" then bold", &[K::Bold]),
        ("\n", &[]),
        ("x", &[K::Spoiler]),
        (" text with ", &[]),
        ("an underlined part", &[K::Underline]),
        ("\nplain line\n", &[]),
        ("A quoted line", &[K::Blockquote { collapsed: false }]),
        ("\n", &[]),
        ("Bold line", &[K::Bold]),
        ("\ncode ", &[]),
        ("abc", &[K::Spoiler]),
        ("\n", &[]),
        ("hidden link", std::slice::from_ref(&link)),
        ("\n", &[]),
        ("a whole hidden line", &[K::Spoiler]),
        ("\n", &[]),
        ("a marked date", &[K::Date(date)]),
    ]);
    let (b, be) = build(&[
        ("Inline ", &[]),
        ("code", &[K::Code]),
        (", a mention ", &[]),
        ("@durov", &[K::Mention]),
        (", a link ", &[]),
        ("https://telegram.org", std::slice::from_ref(&link)),
        (" and a block:\n", &[]),
        (
            "fn main() {\n    println!(\"Hello\");\n}",
            &[K::Pre("rust".into())],
        ),
        ("\nAnd one without a language:\n", &[]),
        ("line one\nline two", &[K::Pre(String::new())]),
        ("\nCall ", &[]),
        ("+1 555 0100", &[K::Phone]),
        (", pay to ", &[]),
        ("4242 4242 4242 4242", &[K::BankCard]),
        (", write to ", &[]),
        ("hello@example.com", &[K::Email]),
        ("\n", &[]),
        ("one-line code", &[K::Code]),
        ("\n", &[]),
        ("another code line", &[K::Code]),
    ]);
    let mut be = be;
    add_syntax(&b, &mut be);
    // Custom emoji (`--demo` answers them with tdesktop's own animations).
    let (c, ce) = build(&[
        ("Custom emoji: ", &[]),
        ("👋", &[K::CustomEmoji(DEMO_CUSTOM_EMOJI[0].0)]),
        (" hello ", &[]),
        ("🎂", &[K::CustomEmoji(DEMO_CUSTOM_EMOJI[1].0)]),
        ("💎", &[K::CustomEmoji(DEMO_CUSTOM_EMOJI[2].0)]),
        (" and ", &[K::Bold]),
        ("🤖", &[K::CustomEmoji(DEMO_CUSTOM_EMOJI[3].0)]),
        (" next to 😀 a regular one", &[]),
    ]);
    vec![(false, a, ae), (true, b, be), (false, c, ce)]
}

/// The demo's reactions: some messages of Alice's chat (userpics), the groups
/// (counts, a custom emoji) and the channel.
pub(super) fn demo_reactions(chat: i64, m: &MessageItem) -> Option<MessageReactions> {
    use describe::ReactionKey as K;
    // The channel's tracks have none: the time gets a line of its own there.
    if m.service.is_some() || (chat == 4 && m.grouped_id.is_some()) {
        return None;
    }
    // Saved Messages: tags.
    if chat == 3 {
        let tag = |e: &str| ReactionButton {
            key: K::Emoji(e.into()),
            count: 1,
            chosen: true,
            userpics: None,
            title: None,
        };
        return match m.id % 3 {
            0 => Some(MessageReactions {
                buttons: vec![tag("❤"), tag("👍")],
                tags: true,
                unread: false,
            }),
            1 => Some(MessageReactions {
                buttons: vec![tag("🔥")],
                tags: true,
                unread: false,
            }),
            _ => None,
        };
    }
    let private = chat == 1;
    let button = |key: K, count: i32, chosen: bool, pics: &[bool]| ReactionButton {
        key,
        count,
        chosen,
        userpics: private.then(|| pics.iter().map(|out| demo_author(*out)).collect()),
        title: None,
    };
    match m.id % 4 {
        1 => Some(MessageReactions {
            buttons: vec![
                button(K::Emoji("❤".into()), 2, true, &[false, true]),
                button(K::Emoji("👍".into()), 1, false, &[false]),
            ],
            tags: false,
            unread: m.out,
        }),
        3 if !private => Some(MessageReactions {
            buttons: vec![
                button(K::Emoji("🔥".into()), 12, false, &[]),
                button(K::Custom(DEMO_CUSTOM_EMOJI[1].0), 5, true, &[]),
                button(K::Emoji("😂".into()), 3, false, &[]),
                button(K::Emoji("🎉".into()), 1_234, false, &[]),
            ],
            tags: false,
            unread: false,
        }),
        _ => None,
    }
}

pub(super) fn demo_toggle(
    reactions: Option<MessageReactions>,
    key: &describe::ReactionKey,
    private: bool,
) -> Option<MessageReactions> {
    let mut r = reactions.unwrap_or_default();
    let was = r.buttons.iter().any(|b| b.chosen && b.key == *key);
    for b in &mut r.buttons {
        if b.chosen {
            b.chosen = false;
            b.count -= 1;
            if let Some(pics) = &mut b.userpics {
                pics.retain(|a| a.key != demo_author(true).key);
            }
        }
    }
    if !was {
        match r.buttons.iter_mut().find(|b| b.key == *key) {
            Some(b) => {
                b.chosen = true;
                b.count += 1;
                if let Some(pics) = &mut b.userpics {
                    pics.push(demo_author(true));
                }
            }
            None => r.buttons.push(ReactionButton {
                key: key.clone(),
                count: 1,
                chosen: true,
                userpics: private.then(|| vec![demo_author(true)]),
                title: None,
            }),
        }
    }
    r.buttons.retain(|b| b.count > 0);
    (!r.buttons.is_empty()).then_some(r)
}

/// The demo's styles: the server's eight with the demo's animations, then
/// the ones made in this run.
pub(super) fn demo_ai_tones(own: &[tdr_data::ai_compose::Tone]) -> Vec<tdr_data::ai_compose::Tone> {
    let defaults = [
        ("voice", "Voice"),
        ("formal", "Formal"),
        ("short", "Short"),
        ("tribal", "Tribal"),
        ("corp", "Corp"),
        ("biblical", "Biblical"),
        ("viking", "Viking"),
        ("zen", "Zen"),
    ];
    defaults
        .iter()
        .enumerate()
        .map(|(i, (tone, title))| tdr_data::ai_compose::Tone {
            title: (*title).into(),
            emoji_id: DEMO_CUSTOM_EMOJI[i % DEMO_CUSTOM_EMOJI.len()].0,
            is_default: true,
            default_type: (*tone).into(),
            ..Default::default()
        })
        .chain(own.iter().cloned())
        .collect()
}

/// The demo's style of another user ("Pirate" by Alice, `t.me/addstyle/pirate`).
pub(super) fn demo_pirate_tone() -> tdr_data::ai_compose::Tone {
    tdr_data::ai_compose::Tone {
        id: 7100,
        access_hash: 1,
        slug: "pirate".into(),
        title: "Pirate".into(),
        emoji_id: DEMO_CUSTOM_EMOJI[3 % DEMO_CUSTOM_EMOJI.len()].0,
        installs: 1284,
        author_id: 1,
        author_name: "Alice".into(),
        example: Some(demo_pirate_example(0)),
        ..Default::default()
    }
}

/// The preview's examples of the demo style.
pub(super) fn demo_pirate_example(num: i32) -> tdr_data::ai_compose::Example {
    let pairs = [
        (
            "Hi! Are we still meeting tomorrow at 10?",
            "Ahoy, matey! Be we still droppin' anchor together on the morrow at ten bells?",
        ),
        (
            "Sorry, I'll be a bit late today.",
            "Beggin' yer pardon, the winds be against me — I'll reach port a wee bit late today!",
        ),
        (
            "Thanks for the help with the project!",
            "Many thanks for helpin' hoist the sails on this here voyage, ye fine sea dog!",
        ),
    ];
    let (from, to) = pairs[num.rem_euclid(pairs.len() as i32) as usize];
    tdr_data::ai_compose::Example {
        from: (from.into(), Vec::new()),
        to: (to.into(), Vec::new()),
    }
}

/// The demo's AI: proofreading marks a made-up change, a translation and a
/// style are tidier texts.
pub(super) fn demo_ai_composed(
    request: &tdr_data::ai_compose::Request,
) -> tdr_data::ai_compose::Composed {
    use tdr_data::ai_compose::{Composed, Diff, DiffEntity, DiffKind};
    let tidy = demo_enhanced(&request.text);
    let mut text = match (&request.translate_to, &request.tone) {
        (Some(lang), _) => format!("[{lang}] {tidy}"),
        (None, Some(tdr_data::ai_compose::ToneRef::Default(tone))) if tone != "voice" => {
            format!("{tidy} ({tone})")
        }
        _ => tidy,
    };
    if request.emojify {
        text.push_str(" ✨");
    }
    let diff = request.proofread.then(|| {
        let units = |s: &str| s.encode_utf16().count() as i32;
        let first = text.split_whitespace().next().unwrap_or("").to_string();
        Diff {
            text: format!("{}{}", first, &text[first.len()..]),
            entities: vec![DiffEntity {
                offset: 0,
                length: units(&first),
                kind: DiffKind::Replace(first.to_lowercase()),
            }],
        }
    });
    Composed {
        text,
        entities: Vec::new(),
        diff,
    }
}

pub(super) fn demo_enhanced(text: &str) -> String {
    let mut out = String::new();
    for sentence in text.split_inclusive(['.', '!', '?']) {
        let words: Vec<&str> = sentence
            .split_whitespace()
            .filter(|w| !matches!(w.to_lowercase().trim_matches(','), "um" | "uh" | "like"))
            .collect();
        if words.is_empty() {
            continue;
        }
        let mut sentence = words.join(" ");
        if let Some(first) = sentence.chars().next() {
            sentence.replace_range(..first.len_utf8(), &first.to_uppercase().to_string());
        }
        if !sentence.ends_with(['.', '!', '?']) {
            sentence.push('.');
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&sentence);
    }
    out
}

/// A file with nothing in it, for the demo's to be made of.
pub(super) fn demo_document() -> tdr_data::media::DocRef {
    tdr_data::media::DocRef {
        id: 0,
        access_hash: 0,
        file_reference: Vec::new(),
        dc_id: 0,
        size: 0,
        mime: String::new(),
        name: String::new(),
        kind: tdr_data::media::DocKind::File,
        w: 0,
        h: 0,
        duration: 0.,
        waveform: Vec::new(),
        performer: String::new(),
        title: String::new(),
        sticker: None,
        alt: String::new(),
        thumbs: Vec::new(),
        stripped: None,
        small_video: None,
        once: false,
        raw: None,
        qualities: Vec::new(),
    }
}

pub(super) fn demo_photo(id: i64, w: i32, h: i32) -> tdr_data::media::PhotoRef {
    tdr_data::media::PhotoRef {
        id,
        access_hash: 0,
        file_reference: Vec::new(),
        dc_id: 0,
        sizes: vec![tdr_data::media::SizeRef {
            kind: "x".into(),
            w,
            h,
            size: w * h / 8,
        }],
        stripped: None,
        web: None,
    }
}

pub(crate) fn demo_media_history(start: i32) -> Vec<MessageItem> {
    use tdr_data::media::{
        ContactView, DocKind, DocRef, GeoView, MediaView as V, PollAnswerView, PollView, SizeRef,
        StickerFormat, WebPageView,
    };
    let size = |kind: &str, w: i32, h: i32| SizeRef {
        kind: kind.into(),
        w,
        h,
        size: w * h / 8,
    };
    let photo = demo_photo;
    let doc = |id: i64, kind: DocKind| DocRef {
        id,
        kind,
        ..demo_document()
    };
    let video = |id: i64, kind: DocKind, w: i32, h: i32, duration: f64, bytes: i64| DocRef {
        w,
        h,
        duration,
        size: bytes,
        mime: "video/mp4".into(),
        thumbs: vec![size("m", 320, 320 * h / w.max(1))],
        ..doc(id, kind)
    };
    let mut entries: Vec<(bool, String, Option<V>, Option<i64>)> = Vec::new();
    let mut push = |out: bool, text: &str, view: Option<V>, group: Option<i64>| {
        entries.push((out, text.to_string(), view, group));
    };
    push(
        false,
        "A photo with a caption under it.",
        Some(V::Photo {
            photo: photo(501, 1280, 853),
            spoiler: false,
        }),
        None,
    );
    push(
        true,
        "",
        Some(V::Photo {
            photo: photo(502, 900, 1200),
            spoiler: false,
        }),
        None,
    );
    for (k, (w, h)) in [(1280, 960), (800, 1200), (1200, 800)]
        .into_iter()
        .enumerate()
    {
        push(
            false,
            if k == 0 { "An album of three" } else { "" },
            Some(V::Photo {
                photo: photo(503 + k as i64, w, h),
                spoiler: false,
            }),
            Some(77),
        );
    }
    for (k, (w, h)) in [(1000, 1000), (1280, 720), (720, 1280), (900, 900)]
        .into_iter()
        .enumerate()
    {
        push(
            true,
            "",
            Some(V::Photo {
                photo: photo(510 + k as i64, w, h),
                spoiler: false,
            }),
            Some(78),
        );
    }
    push(
        false,
        "",
        Some(V::Document {
            doc: DocRef {
                qualities: vec![
                    video(5202, DocKind::Video, 854, 480, 95., 6_100_000),
                    video(5203, DocKind::Video, 640, 360, 95., 3_200_000),
                ],
                ..video(520, DocKind::Video, 1280, 720, 95., 15_400_000)
            },
            spoiler: false,
        }),
        None,
    );
    push(
        true,
        "",
        Some(V::Document {
            doc: video(521, DocKind::Gif, 480, 270, 3., 820_000),
            spoiler: false,
        }),
        None,
    );
    push(
        false,
        "",
        Some(V::Document {
            doc: video(522, DocKind::Round, 240, 240, 12., 900_000),
            spoiler: false,
        }),
        None,
    );
    // An own round video too (its transcribe button sits left of it).
    push(
        true,
        "",
        Some(V::Document {
            doc: video(523, DocKind::Round, 240, 240, 9., 640_000),
            spoiler: false,
        }),
        None,
    );
    push(
        false,
        "",
        Some(V::Document {
            doc: DocRef {
                w: 512,
                h: 512,
                sticker: Some(StickerFormat::Tgs),
                alt: "🎂".into(),
                ..doc(DEMO_CUSTOM_EMOJI[1].0, DocKind::Sticker)
            },
            spoiler: false,
        }),
        None,
    );
    push(true, "❤", None, None);
    push(false, "😀😎", None, None);
    push(true, "👍👍👍", None, None);
    // Custom emoji only (`\u{1}` marks them): two, then five in two lines.
    push(false, "\u{1}👋🎂", None, None);
    push(true, "\u{1}👋🎂👋\n🎂👋", None, None);
    push(
        false,
        "",
        Some(V::Document {
            doc: DocRef {
                name: "Quarterly report 2026.pdf".into(),
                mime: "application/pdf".into(),
                size: 2_457_600,
                ..doc(530, DocKind::File)
            },
            spoiler: false,
        }),
        None,
    );
    push(
        true,
        "The file with a preview.",
        Some(V::Document {
            doc: DocRef {
                name: "sunset.png".into(),
                mime: "image/png".into(),
                size: 12_812_000,
                thumbs: vec![size("m", 320, 213)],
                ..doc(531, DocKind::File)
            },
            spoiler: false,
        }),
        None,
    );
    push(
        false,
        "",
        Some(V::Document {
            doc: DocRef {
                performer: "Daft Punk".into(),
                title: "Get Lucky".into(),
                duration: 248.,
                size: 9_961_472,
                mime: "audio/mpeg".into(),
                ..doc(532, DocKind::Audio)
            },
            spoiler: false,
        }),
        None,
    );
    push(
        true,
        "",
        Some(V::Document {
            doc: DocRef {
                duration: 12.,
                size: 48_000,
                mime: "audio/ogg".into(),
                waveform: (0..100)
                    .map(|i: i32| ((i * 37 % 29 + (i % 7) * 2) % 31) as u8)
                    .collect(),
                ..doc(533, DocKind::Voice)
            },
            spoiler: false,
        }),
        None,
    );
    let answer = |text: &str, voters: i32, chosen: bool| PollAnswerView {
        option: text.as_bytes().to_vec(),
        text: text.into(),
        voters,
        chosen,
        ..Default::default()
    };
    push(
        false,
        "",
        Some(V::Poll(PollView {
            question: "Which theme do you use?".into(),
            answers: vec![
                answer("Day", 0, false),
                answer("Night", 0, false),
                answer("Both, it depends", 0, false),
            ],
            id: 1,
            total_voters: 128,
            ..Default::default()
        })),
        None,
    );
    push(
        true,
        "",
        Some(V::Poll(PollView {
            question: "When is the next release?".into(),
            answers: vec![
                answer("This week", 34, true),
                answer("Next month", 51, false),
                answer("When it's done", 15, false),
            ],
            id: 2,
            total_voters: 100,
            public: true,
            voted: true,
            creator: true,
            recent: vec![PeerKey::user(1), PeerKey::user(2)],
            ..Default::default()
        })),
        None,
    );
    push(
        false,
        "",
        Some(V::Poll(PollView {
            question: "What does Rust call its package manager?".into(),
            answers: vec![
                answer("Crate", 4, false),
                answer("Cargo", 21, false),
                answer("Ferris", 9, false),
            ],
            id: 3,
            total_voters: 34,
            quiz: true,
            solution: Some((
                "Cargo builds the code and downloads its libraries, the crates.".into(),
                Vec::new(),
            )),
            ..Default::default()
        })),
        None,
    );
    push(
        false,
        "",
        Some(V::Poll(PollView {
            question: "Which features do you use every day?".into(),
            answers: vec![
                answer("Folders", 12, false),
                answer(
                    "Search in chats and in the posts of channels, with all of its tabs",
                    7,
                    false,
                ),
                answer("Voice messages", 0, false),
            ],
            id: 4,
            total_voters: 15,
            multiple: true,
            public: true,
            open: true,
            close_date: Some(chrono::Local::now().timestamp() as i32 + 90 * 60),
            recent: vec![PeerKey::user(3), PeerKey::user(1)],
            ..Default::default()
        })),
        None,
    );
    push(
        false,
        "https://telegram.org/blog",
        Some(V::WebPage(WebPageView {
            url: "https://telegram.org/blog".into(),
            kind: "photo".into(),
            site_name: "Telegram".into(),
            title: "Telegram Desktop: fast and secure".into(),
            description:
                "A new version with message effects, tags in Saved Messages and much more.".into(),
            author: String::new(),
            photo: Some(photo(540, 1200, 630)),
            document: None,
            large_media: true,
            duration: None,
            iv: true,
            set_stickers: Vec::new(),
            emoji_set: false,
            gift: None,
            gift_docs: Vec::new(),
        })),
        None,
    );
    push(
        true,
        "https://github.com/telegramdesktop/tdesktop",
        Some(V::WebPage(WebPageView {
            url: "https://github.com/telegramdesktop/tdesktop".into(),
            kind: "article".into(),
            site_name: "GitHub".into(),
            title: "telegramdesktop/tdesktop".into(),
            description: "Telegram Desktop messaging app.".into(),
            author: String::new(),
            photo: Some(photo(541, 400, 400)),
            document: None,
            large_media: false,
            duration: None,
            iv: false,
            set_stickers: Vec::new(),
            emoji_set: false,
            gift: None,
            gift_docs: Vec::new(),
        })),
        None,
    );
    push(
        false,
        "",
        Some(V::Geo(GeoView {
            lat: 52.52,
            long: 13.40,
            access_hash: 0,
            title: "Brandenburger Tor".into(),
            address: "Pariser Platz, 10117 Berlin".into(),
            live_period: None,
        })),
        None,
    );
    push(
        true,
        "",
        Some(V::Geo(GeoView {
            lat: 48.85,
            long: 2.35,
            access_hash: 0,
            title: String::new(),
            address: String::new(),
            live_period: None,
        })),
        None,
    );
    push(
        false,
        "",
        Some(V::Contact(ContactView {
            first_name: "Alice".into(),
            last_name: "Johnson".into(),
            phone: "+1 555 0123".into(),
            user_id: 1,
        })),
        None,
    );
    push(false, "", Some(V::Unsupported), None);
    let gift = gifts::demo_gifts(PeerKey::user(1), Default::default())
        .into_iter()
        .next();
    push(
        true,
        "https://t.me/nft/DemoDiamond-1200",
        gift.map(|gift| {
            let u = gift.unique.expect("a collectible");
            V::WebPage(WebPageView {
                url: format!("https://t.me/nft/{}", u.slug),
                kind: "telegram_nft".into(),
                site_name: "Telegram".into(),
                title: format!("{} #{}", u.title, u.num),
                description: format!("Model: {}\nSymbol: {}", u.model.name, u.symbol.name),
                author: String::new(),
                photo: None,
                document: None,
                large_media: false,
                duration: None,
                iv: false,
                set_stickers: Vec::new(),
                emoji_set: false,
                gift: Some(Box::new(u)),
                gift_docs: Vec::new(),
            })
        }),
        None,
    );
    push(
        true,
        "https://t.me/durov",
        Some(V::WebPage(WebPageView {
            url: "https://t.me/durov".into(),
            kind: "telegram_user".into(),
            site_name: "Telegram".into(),
            title: "Pavel Durov".into(),
            description: String::new(),
            author: String::new(),
            photo: Some(photo(542, 320, 320)),
            document: None,
            large_media: false,
            duration: None,
            iv: false,
            set_stickers: Vec::new(),
            emoji_set: false,
            gift: None,
            gift_docs: Vec::new(),
        })),
        None,
    );
    push(
        false,
        "https://example.com/waves",
        Some(V::WebPage(WebPageView {
            url: "https://example.com/waves".into(),
            kind: "gif".into(),
            site_name: "Example".into(),
            title: "Waves, again and again".into(),
            description: String::new(),
            author: String::new(),
            photo: None,
            document: Some(DocRef {
                name: "waves.mp4".into(),
                ..video(522, DocKind::Gif, 480, 270, 3., 820_000)
            }),
            large_media: true,
            duration: None,
            iv: false,
            set_stickers: Vec::new(),
            emoji_set: false,
            gift: None,
            gift_docs: Vec::new(),
        })),
        None,
    );
    // One in the sent quality alone, upright: the viewer offers speeds for it.
    push(
        false,
        "",
        Some(V::Document {
            doc: video(5204, DocKind::Video, 720, 1280, 20., 2_400_000),
            spoiler: false,
        }),
        None,
    );
    for (k, (name, size)) in [("notes.txt", 184), ("report-final.pdf", 9_830_000)]
        .into_iter()
        .enumerate()
    {
        push(
            true,
            if k == 1 {
                "Two files in one message"
            } else {
                ""
            },
            Some(V::Document {
                doc: DocRef {
                    name: name.into(),
                    size,
                    mime: "text/plain".into(),
                    ..doc(550 + k as i64, DocKind::File)
                },
                spoiler: false,
            }),
            Some(79),
        );
    }
    for (k, title) in ["First track", "Second track", "Third track"]
        .into_iter()
        .enumerate()
    {
        push(
            false,
            "",
            Some(V::Document {
                doc: DocRef {
                    name: format!("{title} (demo mix) with a very long file name.mp3"),
                    duration: 99. + k as f64 * 10.,
                    size: 3_900_000,
                    mime: "audio/mpeg".into(),
                    ..doc(560 + k as i64, DocKind::Audio)
                },
                spoiler: false,
            }),
            Some(80),
        );
    }
    // A bot's invoices: with a picture, and one that is only a text.
    for (k, title) in ["A year of maps", "A month of maps"]
        .into_iter()
        .enumerate()
    {
        entries.push((
            false,
            String::new(),
            Some(V::Invoice {
                title: title.into(),
                description: "Fresh maps of all the lakes, every week, dry when they arrive."
                    .into(),
                amount: 129_900,
                currency: "RUB".into(),
                receipt: None,
                test: false,
                paid_media: false,
                photo: (k == 0).then(|| photo(650, 640, 360)),
            }),
            None,
        ));
    }
    for doc in player::demo_songs() {
        let view = V::Document {
            doc,
            spoiler: false,
        };
        entries.push((false, String::new(), Some(view), None));
    }
    for (out, doc) in player::demo_voices() {
        let view = V::Document {
            doc,
            spoiler: false,
        };
        entries.push((out, String::new(), Some(view), None));
    }
    let count = entries.len() as i32;
    entries
        .into_iter()
        .enumerate()
        .map(|(i, (out, text, view, group))| {
            let date = start + i as i32 * 60;
            // Every character of a `\u{1}` text is a custom emoji.
            let (text, entities) = match text.strip_prefix('\u{1}') {
                Some(rest) => {
                    let entities = rest
                        .char_indices()
                        .filter(|(_, ch)| *ch != '\n')
                        .enumerate()
                        .map(|(k, (at, ch))| TextEntity {
                            range: at..at + ch.len_utf8(),
                            kind: TextKind::CustomEmoji(
                                DEMO_CUSTOM_EMOJI[k % DEMO_CUSTOM_EMOJI.len()].0,
                            ),
                        })
                        .collect();
                    (rest.to_string(), entities)
                }
                None => (text, Vec::new()),
            };
            MessageItem {
                id: 3000 + i as i32,
                out,
                text,
                media: None,
                service_names: Vec::new(),
                service: None,
                edited: false,
                sending: false,
                read: out.then_some(i as i32 + 2 < count),
                time: present::message_time(date),
                date,
                sender: None,
                author: demo_author(out),
                forwarded: None,
                original: None,
                invert_media: false,
                views_text: None,
                via: None,
                badge: None,
                media_unread: matches!(&view, Some(V::Document { doc, .. })
                    if player::demo_unread(out, doc)),
                community: None,
                gift: None,
                card: None,
                call: None,
                pinned: false,
                markup: None,
                entities,
                forward_date: None,
                edit_date: None,
                perms: MessagePerms::default(),
                post: None,
                reply: None,
                thread_root: None,
                media_view: view.map(Arc::new),
                grouped_id: group,
                reactions: None,
            }
        })
        .chain(
            // Calls: incoming with a duration, a missed one, an outgoing video.
            [
                (false, false, false, Some(343)),
                (false, true, false, None),
                (true, false, true, Some(42)),
            ]
            .into_iter()
            .enumerate()
            .map(|(k, (out, missed, video, duration))| {
                let date = start + (count + k as i32) * 60;
                let service = describe::Service::Call {
                    video,
                    missed,
                    duration,
                };
                MessageItem {
                    id: 3000 + count + k as i32,
                    out,
                    text: String::new(),
                    media: None,
                    service_names: Vec::new(),
                    service: None,
                    edited: false,
                    sending: false,
                    read: out.then_some(false),
                    time: present::message_time(date),
                    date,
                    sender: None,
                    author: demo_author(out),
                    forwarded: None,
                    original: None,
                    invert_media: false,
                    views_text: None,
                    via: None,
                    badge: None,
                    media_unread: false,
                    community: None,
                    gift: None,
                    card: None,
                    call: call_line(&service, out, date),
                    pinned: false,
                    markup: None,
                    entities: Vec::new(),
                    forward_date: None,
                    edit_date: None,
                    perms: MessagePerms::default(),
                    post: None,
                    reply: None,
                    thread_root: None,
                    media_view: None,
                    grouped_id: None,
                    reactions: None,
                }
            }),
        )
        .chain(demo_bot_messages(
            start + (count + 3) * 60,
            3000 + count + 3,
        ))
        .collect()
}

/// The demo's community.
pub(super) const DEMO_COMMUNITY: i64 = 700;

/// The demo bot's commands.
pub(super) fn demo_bot_menu() -> describe::BotMenu {
    let command = |command: &str, description: &str| describe::BotCommand {
        command: command.into(),
        description: description.into(),
    };
    describe::BotMenu {
        commands: vec![
            command("start", "start the bot"),
            command("help", "what the bot can do"),
            command("settings", "language, notifications and other settings"),
            command("status", "show the state of your orders"),
            command("stats", "your numbers for the last month"),
            command("cancel", "stop the current operation"),
        ],
        ..Default::default()
    }
}

/// The topics of the demo's forum.
pub(super) fn demo_topics() -> Vec<TopicItem> {
    let now = Local::now().timestamp() as i32;
    let topic = |id: i32, title: &str, color: i32, text: &str, unread: i32| TopicItem {
        dot: id == 9,
        id,
        title: title.into(),
        icon_color: color,
        icon_emoji: (id == 9).then_some(DEMO_CUSTOM_EMOJI[0].0),
        general: id == 1,
        last: LastLine {
            prefix: Some("Bob".into()),
            text: text.into(),
            ..Default::default()
        },
        time: present::dialogs_date(now - id * 3600, Local::now()),
        unread,
        muted: matches!(id, 7 | 9),
        pinned: id == 2,
        closed: id == 11,
        can_write: id != 11,
    };
    vec![
        topic(2, "Chat rules", 0xFB6F5F, "Be nice to each other", 0),
        topic(1, "General", 0, "Hi everyone!", 12),
        topic(7, "Mockups", 0x6FB9F0, "New screens are up", 3),
        topic(9, "Releases", 0x8EEE98, "v0.2 is out", 0),
        topic(11, "Ideas", 0xFFD67E, "What about dark icons?", 0),
    ]
}

/// A bot's message with inline buttons, then one with a reply keyboard.
pub(super) fn demo_bot_messages(date: i32, id: i32) -> Vec<MessageItem> {
    use describe::{BotAction as A, BotButton as B, ButtonColor as Color, Markup};
    let b = |text: &str, action: A| B {
        text: text.into(),
        action,
        color: Default::default(),
        icon: None,
    };
    let colored = |mut button: B, color: Color| {
        button.color = color;
        button
    };
    let inline = Markup::Inline(vec![
        vec![
            b("Open site", A::Url("https://telegram.org".into())),
            colored(b("Press me", A::Callback(b"demo".to_vec())), Color::Primary),
        ],
        vec![
            colored(b("Delete", A::Callback(b"demo".to_vec())), Color::Danger),
            colored(b("Confirm", A::Callback(b"demo".to_vec())), Color::Success),
        ],
        vec![b("Copy the code", A::Copy("NAOMI-2026".into()))],
        vec![b("Pay XTR 1,000", A::Buy)],
    ]);
    let keyboard = Markup::Keyboard {
        rows: vec![
            vec![
                colored(b("Yes", A::Text), Color::Success),
                colored(b("No", A::Text), Color::Danger),
            ],
            vec![b("Maybe later", A::Text)],
        ],
        resize: true,
        single_use: false,
        placeholder: None,
    };
    [
        ("Choose what to do:", inline),
        ("Do you like it?", keyboard),
    ]
    .into_iter()
    .enumerate()
    .map(|(k, (text, markup))| MessageItem {
        id: id + k as i32,
        out: false,
        text: text.into(),
        media: None,
        service_names: Vec::new(),
        service: None,
        edited: false,
        sending: false,
        read: None,
        time: present::message_time(date + k as i32 * 60),
        date: date + k as i32 * 60,
        sender: None,
        author: demo_author(false),
        forwarded: None,
        original: None,
        invert_media: false,
        views_text: None,
        via: None,
        badge: None,
        media_unread: false,
        community: None,
        gift: None,
        card: None,
        call: None,
        pinned: false,
        markup: Some(Arc::new(markup)),
        entities: Vec::new(),
        forward_date: None,
        edit_date: None,
        perms: MessagePerms::default(),
        post: None,
        reply: None,
        thread_root: None,
        media_view: None,
        grouped_id: None,
        reactions: None,
    })
    .collect()
}

/// A tag of the demo's Saved Messages put on or taken off.
pub(super) fn demo_toggle_tag(
    reactions: Option<MessageReactions>,
    key: &describe::ReactionKey,
) -> Option<MessageReactions> {
    let mut r = reactions.unwrap_or(MessageReactions {
        buttons: Vec::new(),
        tags: true,
        unread: false,
    });
    if r.buttons.iter().any(|b| b.key == *key) {
        r.buttons.retain(|b| b.key != *key);
    } else {
        r.buttons.push(ReactionButton {
            key: key.clone(),
            count: 1,
            chosen: true,
            userpics: None,
            title: None,
        });
    }
    (!r.buttons.is_empty()).then_some(r)
}

/// The demo's messages as they come to the Replies chat: from groups, each with
/// what it replies to and where it is.
pub(super) fn demo_as_replies(messages: &mut [MessageItem]) {
    let incoming = (messages.iter_mut()).filter(|m| !m.out && m.service.is_none());
    for (k, m) in incoming.enumerate() {
        m.author = demo_author(false);
        m.author.badge = match k % 3 {
            0 => PeerBadge::Premium,
            1 => PeerBadge::Status {
                id: DEMO_CUSTOM_EMOJI[1].0,
                verified: false,
            },
            _ => PeerBadge::None,
        };
        m.sender = Some(("Bob Smith".into(), m.author.color));
        m.original = Some((PeerKey::user(1), m.id));
        m.forwarded = None;
        let (group, text, accent, type_icon) = match k % 4 {
            0 => ("Weekend Hiking", "\u{1f600}", 0, None),
            1 => (
                "A group with a long name that takes two lines of the reply",
                "What do you think about the river trail this time?",
                0,
                None,
            ),
            2 => (
                "Rust Developers",
                "a song.mp3",
                "a song.mp3".len(),
                Some(TypeIcon::Audio),
            ),
            _ => (
                "Design Team",
                "A longer message that was replied to: it goes on for several lines, \
                 because a reply from another chat shows up to five lines of it here, \
                 and the rest of the text is cut at the end of the last one.",
                0,
                None,
            ),
        };
        let missing = k % 7 == 5;
        m.reply = Some(ReplyLine {
            peer: PeerKey::user(2),
            msg_id: 1001,
            name: if missing {
                "Deleted message".into()
            } else {
                "Alex".into()
            },
            color: (!missing).then(|| color_index(103)),
            text: text.into(),
            quote: false,
            image: None,
            type_icon,
            accent,
            custom: Vec::new(),
            missing,
            multiline: !missing,
            peer_icon: Some(ReplyPeerIcon::Group),
            group: Some(group.into()),
        });
    }
}

pub(super) fn demo_author(out: bool) -> Author {
    if out {
        Author {
            key: Some(PeerKey::user(103)),
            initials: "ME".into(),
            color: color_index(103),
            photo: None,
            verification: None,
            badge: PeerBadge::None,
        }
    } else {
        Author {
            key: Some(PeerKey::user(202)),
            initials: "BO".into(),
            color: color_index(2),
            photo: None,
            verification: Some(DEMO_VERIFICATION),
            badge: PeerBadge::None,
        }
    }
}

/// Where the demo's downloads go: never the user's Downloads folder.
pub(super) fn demo_downloads_folder() -> PathBuf {
    std::env::temp_dir().join("naomirust-demo-downloads")
}

/// Fake chats for screenshots and UI work without an account (`--demo`).
/// Fake chats for checks and screenshots. `account` (0-based) picks which demo account
/// this is (the accounts list of `--accounts`).
pub fn start_demo(
    account: usize,
) -> (
    mpsc::UnboundedSender<Command>,
    mpsc::UnboundedReceiver<Update>,
) {
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<Command>();
    let self_cmd = cmd_tx.downgrade();
    let mut demo_cancelled: HashSet<String> = HashSet::new();
    let mut sending_files = send_files::State::default();
    let demo_downloads: Arc<std::sync::Mutex<Vec<crate::downloads::DownloadItem>>> =
        Default::default();
    let demo_download_cancelled: Arc<std::sync::Mutex<HashSet<String>>> = Default::default();
    // Another's style saved earlier (its author shows under the result).
    let mut demo_tones: Vec<tdr_data::ai_compose::Tone> = vec![demo_pirate_tone()];
    let (up_tx, up_rx) = mpsc::unbounded_channel();
    // Reactions changed by clicks: (chat, message) to what it shows now.
    let mut demo_reacted: HashMap<(i64, i32), Option<MessageReactions>> = HashMap::new();
    let now = Local::now();
    let today = move |h: u32, m: u32| {
        now.date_naive()
            .and_hms_opt(h, m, 0)
            .and_then(|t| t.and_local_timezone(Local).single())
            .map_or(0, |t| t.timestamp() as i32)
    };
    let day = 86_400;
    let line = |prefix: Option<&str>, accent: Option<&str>, text: &str| LastLine {
        prefix: prefix.map(Into::into),
        accent: accent.map(Into::into),
        text: text.into(),
        ..Default::default()
    };
    // The demo's mini pictures (`ItemPreviewImage`).
    let mini = |id: i64, play: bool, round: bool| PreviewImage {
        loc: Some(tdr_data::media::FileLoc::Demo { id, w: 320, h: 240 }),
        stripped: None,
        origin: (PeerKey::user(0), 0),
        play,
        round,
        spoiler: false,
    };
    // name, kind, last line, unread, muted, pinned, our last message read
    let rows = [
        (
            "Alice Johnson",
            ChatKind::User,
            line(None, None, "See you tomorrow at 10!"),
            2,
            false,
            true,
            None,
            today(9, 0),
        ),
        (
            "Rust Developers",
            ChatKind::Group,
            // Formatting kept in the preview (`DialogsPreviewText`).
            LastLine {
                formats: vec![
                    (4..7, PREVIEW_ITALIC),
                    (8..22, PREVIEW_CODE),
                    (26..31, PREVIEW_UNDERLINE | PREVIEW_STRIKE),
                ],
                ..line(Some("Bob"), None, "the new borrow checker is great")
            },
            14,
            false,
            true,
            None,
            today(8, 7),
        ),
        (
            "Saved Messages",
            ChatKind::User,
            LastLine {
                images: vec![mini(901, false, false)],
                ..line(None, Some("Photo"), "")
            },
            0,
            false,
            true,
            None,
            today(7, 14) - day,
        ),
        (
            "Telegram Tips",
            ChatKind::Channel,
            LastLine {
                images: vec![
                    mini(902, false, false),
                    mini(903, true, false),
                    mini(904, false, false),
                ],
                ..line(None, None, "Pin your important chats")
            },
            554,
            true,
            false,
            None,
            today(6, 21) - day,
        ),
        (
            "Mom",
            ChatKind::User,
            line(None, None, "Call me when you can ❤"),
            0,
            false,
            false,
            Some(true),
            today(5, 28) - 2 * day,
        ),
        (
            "Weekend Hiking",
            ChatKind::Group,
            line(Some("Carol"), Some("Voice message"), ""),
            37,
            true,
            false,
            None,
            today(4, 35) - 3 * day,
        ),
        (
            "Daniel",
            ChatKind::User,
            LastLine {
                images: vec![mini(905, true, true)],
                ..line(None, Some("Video message"), "")
            },
            0,
            false,
            false,
            Some(false),
            today(3, 42) - 4 * day,
        ),
        (
            "Design Team",
            ChatKind::Group,
            line(None, Some("Eve joined the group"), ""),
            3,
            false,
            false,
            None,
            today(2, 49) - 10 * day,
        ),
        (
            "Smart Help",
            ChatKind::Bot,
            line(None, None, "Hello! How can I help?"),
            0,
            false,
            false,
            None,
            today(1, 0) - 20 * day,
        ),
    ];
    // `--replies`: the media chat looks as the Replies chat.
    let demo_replies = std::env::args().any(|a| a == "--replies");
    let dialogs: Vec<DialogItem> = rows
        .iter()
        .enumerate()
        .map(
            |(i, (name, kind, last, unread, muted, pinned, read, date))| DialogItem {
                peer: PeerKey::user(i as i64 + 1),
                unread_reactions: i32::from(i == 0),
                name: name.to_string(),
                initials: initials(name),
                color: color_index(i as i64 + 1),
                photo: None,
                kind: *kind,
                is_saved: *name == "Saved Messages",
                is_replies: i == 6 && demo_replies,
                // The demo shows every badge (an emoji status of a demo
                // custom emoji).
                badge: match *name {
                    "Telegram Tips" => PeerBadge::Verified,
                    "Alice Johnson" => PeerBadge::Premium,
                    "Mom" => PeerBadge::Status {
                        id: DEMO_CUSTOM_EMOJI[1].0,
                        verified: false,
                    },
                    _ => PeerBadge::None,
                },
                verification: (*kind == ChatKind::Bot || *name == "Design Team")
                    .then_some(DEMO_VERIFICATION),
                last: last.clone(),
                last_read: *read,
                time: present::dialogs_date(*date, now),
                unread: *unread,
                muted: *muted,
                pinned: *pinned,
                draft: None,
                // The last few messages of each chat are unread.
                read_inbox_max_id: 1005,
                // Alice is online, for the userpic dot.
                lastseen: match i {
                    0 => Some(describe::Lastseen::Online { until: i32::MAX }),
                    4 | 6 => Some(describe::Lastseen::Offline { was: *date }),
                    _ => None,
                },
                // The channel can't be posted to: "Mute" / "Unmute" with both buttons.
                compose: if *kind == ChatKind::Channel {
                    Compose::MuteUnmute {
                        direct: true,
                        gift: true,
                    }
                } else {
                    Compose::Field
                },
                mute_until: None,
                rights: ChatRights {
                    forum: *name == "Design Team",
                    // The first group takes no voice messages (forwards' checks).
                    send: if *kind == ChatKind::Group && *name != "Design Team" {
                        describe::SendBans::everyone(&[describe::SendKind::Voices])
                    } else {
                        Default::default()
                    },
                    ..ChatRights::default()
                },
                // The channel allows a few (`chatReactionsSome`).
                reactions: Some(if *kind == ChatKind::Channel {
                    describe::AllowedReactions {
                        kind: describe::AllowedKind::Some(
                            ["👍", "❤", "🔥", "🎉", "😁"]
                                .iter()
                                .map(|e| describe::ReactionKey::Emoji((*e).to_string()))
                                .collect(),
                        ),
                        ..Default::default()
                    }
                } else {
                    describe::AllowedReactions::all()
                }),
                extra: RowExtra {
                    main_app: *kind == ChatKind::Bot,
                    bot_menu: (*kind == ChatKind::Bot).then(demo_bot_menu),
                    topics: (*name == "Design Team").then(|| {
                        let mut topics = demo_topics();
                        topics.sort_by_key(|t| t.id != 7);
                        topics
                    }),
                    jump: *name == "Design Team",
                    linked: (*name == "Telegram Tips").then_some(PeerKey::channel(DEMO_COMMUNITY)),
                    ..Default::default()
                },
                status: match kind {
                    ChatKind::Group => "906 members".into(),
                    ChatKind::Channel => "8 subscribers".into(),
                    ChatKind::Bot => "bot".into(),
                    ChatKind::User => "last seen recently".into(),
                },
            },
        )
        .collect();
    // Older quiet chats below, so the list scrolls (scrollbar, "scroll to top").
    let fillers = [
        "Anna", "Boris", "Clara", "Dmitry", "Elena", "Felix", "Gleb", "Hanna",
    ];
    let mut dialogs = dialogs;
    if std::env::args().any(|a| a == "--greeting=bot") {
        dialogs[0].kind = ChatKind::Bot;
        dialogs[0].time = String::new();
    }
    for k in 0..30 {
        let id = rows.len() as i64 + 1 + k;
        let name = format!("{} {}", fillers[k as usize % fillers.len()], k + 1);
        dialogs.push(DialogItem {
            peer: PeerKey::user(id),
            unread_reactions: 0,
            initials: initials(&name),
            name,
            color: color_index(id),
            photo: None,
            kind: ChatKind::User,
            badge: PeerBadge::None,
            verification: None,
            is_saved: false,
            is_replies: false,
            last: line(None, None, "ok"),
            last_read: None,
            time: present::dialogs_date(today(12, 0) - (30 + k as i32) * day, now),
            unread: if k == 3 { 1_234_567 } else { 0 },
            muted: false,
            pinned: false,
            draft: None,
            read_inbox_max_id: 1005,
            status: "last seen a long time ago".into(),
            lastseen: None,
            compose: Compose::Field,
            mute_until: None,
            rights: ChatRights::default(),
            reactions: Some(describe::AllowedReactions::all()),
            extra: Default::default(),
        });
    }
    let _ = up_tx.send(Update::Dialogs {
        folder: 0,
        list: dialogs.clone(),
    });
    // The archive: old chats, two of them unread.
    let archived: Vec<DialogItem> = [
        "Old Project",
        "Crypto News",
        "School Friends",
        "Archived Forum",
        "Book Club",
        "Gym Buddies",
        "Travel 2024",
        "Neighbours",
        "Car Club",
        "Photo Tips",
    ]
    .iter()
    .enumerate()
    .map(|(k, name)| {
        let id = 500 + k as i64;
        DialogItem {
            peer: PeerKey::user(id),
            unread_reactions: i32::from(k == 1),
            initials: initials(name),
            name: name.to_string(),
            color: color_index(id),
            photo: None,
            kind: if k % 3 == 1 {
                ChatKind::Channel
            } else if k % 3 == 2 || k == 3 {
                ChatKind::Group
            } else {
                ChatKind::User
            },
            badge: PeerBadge::None,
            verification: None,
            is_saved: false,
            is_replies: false,
            last: line(None, None, "Archived a while ago"),
            last_read: None,
            time: present::dialogs_date(today(9, 0) - (2 + k as i32) * day, now),
            unread: if k == 1 || k == 4 { 3 } else { 0 },
            pinned: false,
            muted: false,
            draft: None,
            read_inbox_max_id: 1005,
            status: "last seen a long time ago".into(),
            lastseen: None,
            compose: Compose::Field,
            mute_until: Some(i32::MAX),
            rights: ChatRights {
                forum: k == 3,
                ..Default::default()
            },
            reactions: Some(describe::AllowedReactions::all()),
            extra: RowExtra {
                topics: (k == 3).then(demo_topics),
                archived: true,
                ..Default::default()
            },
        }
    })
    .collect();
    let mut archive_in_menu = false;
    let _ = up_tx.send(Update::Archive(Some(demo_archive_row(
        &archived,
        archive_in_menu,
    ))));
    let demo_stories = Arc::new(stories::demo(&dialogs, &archived));
    let _ = up_tx.send(Update::Stories(demo_stories.clone()));
    let mut demo_folder = 0;
    // `--community`: the demo's community is one row of the list.
    let mut demo_collapsed = std::env::args().any(|a| a == "--community");
    if demo_collapsed {
        let _ = up_tx.send(Update::Dialogs {
            folder: 0,
            list: community::demo_list(&dialogs, true),
        });
    }
    // `--folders`: the folder column with a few folders.
    let demo_folders = std::env::args().any(|a| a == "--folders");
    let folder_of = |id: i32, d: &DialogItem| match id {
        1 => matches!(d.kind, ChatKind::User | ChatKind::Bot),
        2 => d.kind == ChatKind::Group,
        3 => d.kind == ChatKind::Channel,
        4 => d.unread > 0,
        5 => matches!(d.peer.id, 2 | 8),
        6 => d.kind == ChatKind::Group,
        _ => true,
    };
    let folder_items = move |list: &[DialogItem]| -> Vec<FolderItem> {
        let folders = [
            (0, "All chats", FilterIcon::All),
            (1, "Personal", FilterIcon::Private),
            (2, "Groups", FilterIcon::Groups),
            (3, "Channels", FilterIcon::Channels),
            (4, "Unread", FilterIcon::Unread),
            (5, "Work", FilterIcon::Work),
            // A long title wraps (up to three lines).
            (6, "Rust and open source projects", FilterIcon::Study),
        ];
        folders
            .iter()
            .map(|(id, title, icon)| {
                let unread: Vec<&DialogItem> = list
                    .iter()
                    .filter(|d| d.unread > 0 && folder_of(*id, d))
                    .collect();
                FolderItem {
                    id: *id,
                    title: title.to_string(),
                    icon: *icon,
                    badge: (!unread.is_empty())
                        .then(|| (unread.len() as u32, unread.iter().all(|d| d.muted))),
                }
            })
            .collect()
    };
    if demo_folders {
        let _ = up_tx.send(Update::Folders(folder_items(&dialogs)));
    }
    // The demo account's own user and counters.
    let names = ["Alex Morgan", "Jamie Lee", "Sam Taylor"];
    let mut me = MeInfo {
        peer: PeerKey::user(103 + account as i64),
        name: names[account % names.len()].into(),
        initials: initials(names[account % names.len()]),
        color: color_index(103 + account as i64),
        photo: None,
        // The second account has Premium and an emoji status.
        premium: account == 1,
        badge: match account {
            1 => PeerBadge::Status {
                id: DEMO_CUSTOM_EMOJI[2].0,
                verified: false,
            },
            _ => PeerBadge::None,
        },
        phone: Some(
            ["+1 555 010 0001", "+44 7700 900123", "+49 151 2345 6789"][account % 3].into(),
        ),
        username: (account != 1).then(|| ["alex_morgan", "", "sam_taylor"][account % 3].into()),
        phone_hidden: false,
    };
    let state = match account {
        0 => AccountState {
            unread: dialogs.iter().map(|d| d.unread.max(0) as u32).sum(),
            unmuted: 3,
            ..Default::default()
        },
        1 => AccountState {
            unread: 303_412,
            unmuted: 1_376,
            ..Default::default()
        },
        _ => AccountState {
            unread: 55_804,
            unread_muted: true,
            ..Default::default()
        },
    };
    let _ = up_tx.send(Update::Me(me.clone()));
    let _ = up_tx.send(Update::AccountState(state));
    // `--typing`: people type and record in the first chats.
    if std::env::args().any(|a| a == "--typing") {
        use tdr_data::SendAction as A;
        let tx = up_tx.clone();
        let doing = [
            (1, 1, "Alice", A::Typing),
            (2, 21, "Bob", A::Typing),
            (2, 22, "Carol", A::Typing),
            (5, 5, "Mom", A::RecordVoice),
            (6, 6, "Work", A::UploadPhoto),
            (7, 7, "Daniel", A::ChooseSticker),
        ];
        std::thread::spawn(move || {
            loop {
                for (chat, user, name, action) in doing {
                    let sent = tx.send(Update::SendAction {
                        peer: PeerKey::user(chat),
                        root: 0,
                        user: PeerKey::user(user),
                        name: name.into(),
                        action: Some(action),
                    });
                    if sent.is_err() {
                        return;
                    }
                }
                std::thread::sleep(Duration::from_secs(4));
            }
        });
    }
    // `--connecting`: the "Connecting..." box, as if the connection were lost.
    let _ = up_tx.send(Update::Connected(
        !std::env::args().any(|a| a == "--connecting"),
    ));
    std::thread::spawn(move || {
        let text =
            |out: bool, text: &str| (out, Some(text.to_string()), None::<&str>, None::<&str>);
        let entries = [
            (false, None, None, Some("Bob Smith joined the group")),
            text(false, "Hey there"),
            text(false, "Hi! Did you try the new client?"),
            text(
                true,
                "Yes — the chat list opens from the cache in about 5 ms.",
            ),
            (false, None, Some("Photo"), None),
            text(false, "That's fast. And the colors?"),
            text(
                true,
                "Taken straight from tdesktop's palette, day and night.",
            ),
            text(
                false,
                "https://example.com/very/long/link/without/any/spaces?utm_source=demo&utm_medium=social&utm_content=link_in_bio&fbclid=PAZnRzaAVi_zNleHRuA2FlbQIxMQBwZG9mAmZkaWQWUSFgPoFLDSR14gI_z30rz-irR2s_T3NydGMGYXBwX2lkDzEyNDAyNDU3NDI4NzQxNAABp",
            ),
            text(
                true,
                "A long paragraph to check wrapping: Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua. Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat.",
            ),
            (false, None, Some("Voice message"), None),
            text(
                false,
                "0101001101001101010110000100101101001001010011100101001101010000010000010100001101000101010100001001001100010101010100111001010100",
            ),
            text(false, "See you tomorrow at 10!"),
        ];
        let count = entries.len() as i32;
        // Two days ago, yesterday, today: date dividers in between.
        let start = today(10, 0) - 2 * day;
        let mut history: Vec<MessageItem> = entries
            .into_iter()
            .enumerate()
            .map(|(i, (out, body, media, service))| {
                let date = start + (i as i32 * 2 * day) / count;
                MessageItem {
                    id: 1000 + i as i32,
                    out,
                    text: body.unwrap_or_default(),
                    media: media.map(Into::into),
                    service_names: Vec::new(),
                    service: service.map(Into::into),
                    edited: i == 5,
                    sending: false,
                    read: out.then_some(i < 6),
                    time: present::message_time(date),
                    date,
                    sender: None,
                    author: demo_author(out),
                    forwarded: None,
                    original: None,
                    invert_media: false,
                    views_text: None,
                    via: None,
                    badge: None,
                    media_unread: false,
                    community: None,
                    gift: None,
                    card: None,
                    call: None,
                    pinned: false,
                    markup: None,
                    entities: Vec::new(),
                    forward_date: None,
                    edit_date: None,
                    perms: MessagePerms::default(),
                    post: None,
                    reply: None,
                    thread_root: None,
                    media_view: None,
                    grouped_id: None,
                    reactions: None,
                }
            })
            .collect();
        // Formatting: a message like the user's test one, then code and links.
        for (k, (out, text, entities)) in demo_formatted(today(10, 0)).into_iter().enumerate() {
            let date = today(10, 0) + k as i32 * 60;
            history.push(MessageItem {
                id: 1000 + count + k as i32,
                out,
                text,
                media: None,
                service_names: Vec::new(),
                service: None,
                edited: false,
                sending: false,
                read: out.then_some(true),
                time: present::message_time(date),
                date,
                sender: None,
                author: demo_author(out),
                forwarded: None,
                original: None,
                invert_media: false,
                views_text: None,
                via: None,
                badge: None,
                media_unread: false,
                community: None,
                gift: None,
                card: None,
                call: None,
                pinned: false,
                markup: None,
                entities,
                forward_date: None,
                edit_date: None,
                perms: MessagePerms::default(),
                post: None,
                reply: None,
                thread_root: None,
                media_view: None,
                grouped_id: None,
                reactions: None,
            });
        }
        // Older demo messages appear 20 at a time when the user scrolls up.
        let mut older_left = 60;
        let mut next_id = 2000;
        // Messages deleted, edited and forwarded in the demo.
        let mut demo_deleted: std::collections::HashSet<(PeerKey, i32)> = Default::default();
        let mut demo_edited: HashMap<(PeerKey, i32), (String, Vec<TextEntity>)> = HashMap::new();
        let mut demo_recent: Vec<PeerKey> = Vec::new();
        let mut demo_forwarded: Vec<(PeerKey, MessageItem)> = Vec::new();
        // The chats' messages as they were last sent.
        let mut demo_sent: HashMap<PeerKey, Vec<MessageItem>> = HashMap::new();
        let mut demo_profiles = profile::DemoState::default();
        // A "go to original" target, sent once with the next histories.
        let mut focus: Option<(PeerKey, i32)> = None;
        while let Some(cmd) = cmd_rx.blocking_recv() {
            match cmd {
                Command::Search(request) => {
                    search::demo(
                        request,
                        &dialogs,
                        &archived,
                        &demo_sent,
                        &mut demo_recent,
                        &up_tx,
                    );
                    continue;
                }
                Command::Player(request) => {
                    player::demo(request, &demo_sent, &up_tx);
                    continue;
                }
                Command::Poll(request) => {
                    std::thread::sleep(Duration::from_millis(350));
                    for answer in polls::demo(&request, &mut demo_sent) {
                        let _ = up_tx.send(Update::Poll(answer));
                    }
                    continue;
                }
                Command::MediaView(request) => media_view::demo(request, &up_tx),
                Command::Profile(request) => {
                    profile::demo(
                        request,
                        &dialogs,
                        &archived,
                        &demo_sent,
                        &mut demo_profiles,
                        &up_tx,
                    );
                    continue;
                }
                Command::ChatAction { .. } | Command::StoriesLoaded(_) => continue,
                Command::Refresh => {
                    demo_folder = 0;
                    let _ = up_tx.send(Update::Archive(Some(demo_archive_row(
                        &archived,
                        archive_in_menu,
                    ))));
                    let _ = up_tx.send(Update::Dialogs {
                        folder: 0,
                        list: community::demo_list(&dialogs, demo_collapsed),
                    });
                    if demo_folders {
                        let _ = up_tx.send(Update::Folders(folder_items(&dialogs)));
                    }
                    let _ = up_tx.send(Update::Stories(demo_stories.clone()));
                    let _ = up_tx.send(Update::Me(me.clone()));
                    let _ = up_tx.send(Update::AccountState(state));
                    let _ = up_tx.send(Update::Connected(true));
                }
                Command::SelectFolder(id) => {
                    demo_folder = id;
                    let shown: Vec<DialogItem> = dialogs
                        .iter()
                        .filter(|d| folder_of(id, d))
                        .cloned()
                        .collect();
                    // The demo answers late, as a server would: the window shows the
                    // folder at once, from what it had.
                    std::thread::sleep(std::time::Duration::from_millis(600));
                    let _ = up_tx.send(Update::Dialogs {
                        folder: id,
                        list: shown,
                    });
                }
                Command::ReorderPinned(order) => {
                    let rank = |d: &DialogItem| order.iter().position(|p| *p == d.peer);
                    let pinned = dialogs.iter().take_while(|d| d.pinned).count();
                    dialogs[..pinned].sort_by_key(|d| rank(d).unwrap_or(usize::MAX));
                    let _ = up_tx.send(Update::Dialogs {
                        folder: demo_folder,
                        list: dialogs.clone(),
                    });
                    continue;
                }
                Command::LoadMoreDialogs
                | Command::LoadNewer(_)
                | Command::Back
                | Command::ReopenChat(_) => continue,
                Command::OpenChatAt { peer, msg_id } => focus = msg_id.map(|m| (peer, m)),
                Command::OpenUsername { username, .. } => {
                    let _ = up_tx.send(Update::Toast(format!("Username @{username} not found.")));
                    continue;
                }
                // The demo has no server: a number nobody has, a known card.
                Command::ResolvePhone(phone) => {
                    std::thread::sleep(std::time::Duration::from_millis(400));
                    let _ = up_tx.send(Update::PhoneResolved { phone, user: None });
                    continue;
                }
                Command::BankCard(number) => {
                    std::thread::sleep(std::time::Duration::from_millis(400));
                    let _ = up_tx.send(Update::BankCard {
                        number,
                        data: Some(tdr_data::BankCard {
                            title: "Demo Bank, Visa".into(),
                            links: vec![("Open in Demo Bank".into(), "https://example.com".into())],
                        }),
                    });
                    continue;
                }
                Command::LogOut => {
                    let _ = up_tx.send(Update::LoggedOut);
                    break;
                }
                Command::OpenArchive => {
                    // Late, as a server would answer.
                    std::thread::sleep(std::time::Duration::from_millis(300));
                    let _ = up_tx.send(Update::Dialogs {
                        folder: ARCHIVE_LIST,
                        list: archived.clone(),
                    });
                    continue;
                }
                Command::CloseArchive | Command::PreloadArchive | Command::Nothing => continue,
                Command::WatchCommunity { on, .. } => {
                    if on {
                        let view = community::demo(&dialogs, demo_collapsed);
                        let _ = up_tx.send(Update::Community(Box::new(view)));
                    }
                    continue;
                }
                Command::CollapseCommunity { on, .. } => {
                    demo_collapsed = on;
                    let view = community::demo(&dialogs, demo_collapsed);
                    let _ = up_tx.send(Update::Community(Box::new(view)));
                    let _ = up_tx.send(Update::Dialogs {
                        folder: demo_folder,
                        list: community::demo_list(&dialogs, demo_collapsed),
                    });
                    continue;
                }
                Command::Join(_) | Command::SetTopicMuted { .. } => continue,
                Command::SaveSendAs { .. } | Command::Pin { .. } => continue,
                Command::BotCallback { peer, msg_id, .. } => {
                    // A bot thinking for a while: the button's loading shows.
                    let up_tx = up_tx.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(1500));
                        let _ = up_tx.send(Update::Toast("Callback answer from the bot".into()));
                        let _ = up_tx.send(Update::BotAnswered { peer, msg_id });
                    });
                    continue;
                }
                Command::OpenForum(peer) => {
                    let topics = demo_topics();
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    let _ = up_tx.send(Update::Topics { peer, topics });
                    continue;
                }
                Command::OpenThread { peer, root, msg_id } => {
                    let mut messages: Vec<MessageItem> =
                        history.iter().rev().take(6).rev().cloned().collect();
                    for m in &mut messages {
                        m.sender = (!m.out).then(|| ("Bob Smith".to_string(), m.author.color));
                    }
                    let _ = up_tx.send(Update::ThreadCount {
                        peer,
                        root,
                        count: 7,
                    });
                    let _ = up_tx.send(Update::History {
                        peer,
                        messages,
                        complete: true,
                        newer: false,
                        focus: msg_id,
                        thread: Some(root),
                    });
                    continue;
                }
                Command::OpenSaved { from } => {
                    let me = PeerKey::user(3);
                    let root = saved_root(from);
                    let mut messages: Vec<MessageItem> =
                        history.iter().rev().take(4).rev().cloned().collect();
                    // From others they are forwards with their own time.
                    for (i, m) in messages.iter_mut().enumerate().filter(|_| from != me) {
                        m.original = Some((from, m.id));
                        let ago = [500, 30, 12, 3][i % 4] * 86_400;
                        m.time = present::date_and_time(present::server_now() as i32 - ago);
                    }
                    let count = messages.len() as i32;
                    let _ = up_tx.send(Update::ThreadCount {
                        peer: me,
                        root,
                        count,
                    });
                    let _ = up_tx.send(Update::History {
                        peer: me,
                        messages,
                        complete: true,
                        newer: false,
                        focus: None,
                        thread: Some(root),
                    });
                    continue;
                }
                Command::OpenComments { channel, post } => {
                    let group = PeerKey::user(2);
                    let root = 5000;
                    let original = history.iter().find(|m| m.id == post).cloned();
                    let mut messages = Vec::new();
                    if let Some(mut m) = original {
                        m.id = root;
                        m.out = false;
                        m.post = None;
                        m.sender = None;
                        m.forwarded = Some(ForwardLine {
                            link: None,
                            name: "Telegram Tips".into(),
                            author: None,
                            story: false,
                        });
                        messages.push(m.clone());
                        messages.push(MessageItem {
                            id: DISCUSSION_STARTED_ID,
                            text: String::new(),
                            service_names: Vec::new(),
                            service: Some("Discussion started".into()),
                            forwarded: None,
                            reply: None,
                            ..m
                        });
                    }
                    for (k, text) in ["Great post!", "Thanks for the tips", "Agreed with Bob"]
                        .iter()
                        .enumerate()
                    {
                        let out = k == 2;
                        let date = start + 2 * day + k as i32 * 600;
                        messages.push(MessageItem {
                            id: root + 1 + k as i32,
                            out,
                            text: text.to_string(),
                            media: None,
                            service_names: Vec::new(),
                            service: None,
                            edited: false,
                            sending: false,
                            read: out.then_some(true),
                            time: present::message_time(date),
                            date,
                            sender: (!out).then(|| ("Bob Smith".to_string(), color_index(2))),
                            author: demo_author(out),
                            forwarded: None,
                            original: None,
                            invert_media: false,
                            views_text: None,
                            via: None,
                            badge: None,
                            media_unread: false,
                            community: None,
                            gift: None,
                            card: None,
                            call: None,
                            pinned: false,
                            markup: None,
                            entities: Vec::new(),
                            forward_date: None,
                            edit_date: None,
                            perms: MessagePerms::default(),
                            post: None,
                            reply: (k == 2).then(|| ReplyLine {
                                peer: group,
                                msg_id: root + 1,
                                name: "Bob Smith".into(),
                                color: Some(color_index(2)),
                                text: "Great post!".into(),
                                quote: false,
                                image: None,
                                type_icon: None,
                                accent: 0,
                                custom: Vec::new(),
                                missing: false,
                                multiline: false,
                                peer_icon: None,
                                group: None,
                            }),
                            thread_root: Some(root),
                            media_view: None,
                            grouped_id: None,
                            reactions: None,
                        });
                    }
                    let _ = channel;
                    let _ = up_tx.send(Update::ThreadCount {
                        peer: group,
                        root,
                        count: 3,
                    });
                    let _ = up_tx.send(Update::History {
                        peer: group,
                        messages,
                        complete: true,
                        newer: false,
                        focus: None,
                        thread: Some(root),
                    });
                    continue;
                }
                Command::Leave(peer) => {
                    dialogs.retain(|d| d.peer != peer);
                    let _ = up_tx.send(Update::Dialogs {
                        folder: demo_folder,
                        list: dialogs
                            .iter()
                            .filter(|d| folder_of(demo_folder, d))
                            .cloned()
                            .collect(),
                    });
                    continue;
                }
                Command::SetPhoneHidden(hidden) => {
                    me.phone_hidden = hidden;
                    let _ = up_tx.send(Update::Me(me.clone()));
                    continue;
                }
                Command::ArchiveInMenu(in_menu) => {
                    archive_in_menu = in_menu;
                    let _ = up_tx.send(Update::Archive(Some(demo_archive_row(
                        &archived,
                        archive_in_menu,
                    ))));
                    continue;
                }
                // The demo's voice messages: a made-up text, piece by piece.
                Command::Transcribe { peer, msg_id, .. } => {
                    let tx = up_tx.clone();
                    std::thread::spawn(move || {
                        let words = "Hi! I'm on my way, I'll be there in about ten minutes. \
                                     Could you put the kettle on, please?";
                        let all: Vec<&str> = words.split(' ').collect();
                        for n in [5, 10] {
                            std::thread::sleep(Duration::from_millis(900));
                            let _ = tx.send(Update::Transcript {
                                peer,
                                msg_id,
                                state: TranscriptState::Partial(all[..n].join(" ")),
                            });
                        }
                        std::thread::sleep(Duration::from_millis(900));
                        let _ = tx.send(Update::Transcript {
                            peer,
                            msg_id,
                            state: TranscriptState::Done(words.into()),
                        });
                    });
                    continue;
                }
                Command::ReadContents { peer, ids } => {
                    player::demo_read(&mut demo_sent, peer, &ids);
                    if let Some(d) = dialogs.iter_mut().find(|d| d.peer == peer) {
                        d.unread_reactions = 0;
                    }
                    let _ = up_tx.send(Update::UnreadReactions {
                        peer,
                        ids: Vec::new(),
                    });
                    let _ = up_tx.send(Update::Dialogs {
                        folder: demo_folder,
                        list: dialogs
                            .iter()
                            .filter(|d| folder_of(demo_folder, d))
                            .cloned()
                            .collect(),
                    });
                    continue;
                }
                Command::SetMuted { peer, mute } => {
                    if let Some(d) = dialogs.iter_mut().find(|d| d.peer == peer) {
                        d.muted = mute;
                    }
                    let _ = up_tx.send(Update::Dialogs {
                        folder: demo_folder,
                        list: dialogs
                            .iter()
                            .filter(|d| folder_of(demo_folder, d))
                            .cloned()
                            .collect(),
                    });
                    continue;
                }
                // Alice's chat has two pinned messages (the bar's checks).
                Command::OpenChat(peer)
                    if dialogs
                        .iter()
                        .any(|d| d.peer == peer && d.name == "Alice Johnson") =>
                {
                    let list = history
                        .iter()
                        .filter(|m| !m.text.is_empty())
                        .take(2)
                        .map(|m| PinnedItem {
                            id: m.id,
                            text: m.text.lines().next().unwrap_or("").to_string(),
                            service: 0,
                            image: None,
                        })
                        .collect();
                    let _ = up_tx.send(Update::Pinned { peer, list });
                    // Its unseen reactions (the corner button, the badge).
                    let unread = dialogs
                        .iter()
                        .find(|d| d.peer == peer)
                        .is_some_and(|d| d.unread_reactions > 0);
                    let ids = history
                        .iter()
                        .filter(|m| unread && m.reactions.as_ref().is_some_and(|r| r.unread))
                        .map(|m| m.id)
                        .collect();
                    let _ = up_tx.send(Update::UnreadReactions { peer, ids });
                }
                Command::OpenChat(peer)
                    if dialogs
                        .iter()
                        .any(|d| d.peer == peer && d.name.starts_with("Daniel")) =>
                {
                    let wallpaper = Arc::new(crate::wallpaper::ChatWallpaper {
                        colors: vec![0x7fa381, 0xfff5c5, 0x336f55, 0xfbe37d],
                        rotation: 0,
                        intensity: 50,
                        pattern: Some(crate::wallpaper::DEFAULT_PATTERN.to_vec()),
                        picture: None,
                        blur: false,
                    });
                    let _ = up_tx.send(Update::Wallpaper {
                        peer,
                        wallpaper: Some(wallpaper),
                    });
                }
                Command::OpenChat(_)
                | Command::CloseChat
                | Command::SaveDraft { .. }
                | Command::Read { .. }
                | Command::WindowActive(_)
                | Command::ViewMessages { .. }
                | Command::ViewsLoaded { .. }
                | Command::ReadThread { .. }
                | Command::TranscriptDone { .. }
                | Command::LoadUserpic { .. }
                | Command::FetchCustomEmoji(_)
                | Command::FetchMedia(..)
                | Command::FetchDownload(_)
                | Command::FetchStream { .. }
                | Command::LoadVideoUserpic
                | Command::RefreshFileReference { .. }
                | Command::RefreshEmojiKeywords { .. }
                | Command::ToggleEmojiSet { .. } => {}
                Command::LoadEmojiSet(set) => {
                    let found = match demo_emoji_sets() {
                        Update::EmojiSets {
                            installed,
                            featured,
                        } => installed.into_iter().chain(featured).find(|s| match &set {
                            tdr_data::emoji_sets::SetRef::Id(id, _) => s.info.id == *id,
                            tdr_data::emoji_sets::SetRef::ShortName(n) => {
                                s.info.short_name.eq_ignore_ascii_case(n)
                            }
                        }),
                        _ => None,
                    };
                    let found = found.or_else(|| stickers::demo_set(&set));
                    let _ = up_tx.send(Update::EmojiSetLoaded { set, found });
                }
                Command::LoadEmojiSets => {
                    let _ = up_tx.send(demo_emoji_sets());
                }
                Command::LoadReactions => {
                    let list: Vec<tdr_data::reactions::Available> = [
                        "👍",
                        "👎",
                        "❤",
                        "🔥",
                        "🥰",
                        "👏",
                        "😁",
                        "🤔",
                        "🤯",
                        "😱",
                        "🤬",
                        "😢",
                        "🎉",
                        "🤩",
                        "🤮",
                        "💩",
                        "🙏",
                        "👌",
                        "🕊",
                        "🤡",
                        "🥱",
                        "🥴",
                        "😍",
                        "🐳",
                        "❤\u{200d}🔥",
                        "🌚",
                        "🌭",
                        "💯",
                        "🤣",
                        "⚡",
                        "🍌",
                        "🏆",
                        "💔",
                        "🤨",
                        "😐",
                        "🍓",
                        "🍾",
                        "💋",
                        "🖕",
                        "😈",
                        "😴",
                        "😭",
                        "🤓",
                        "👻",
                        "👨\u{200d}💻",
                        "👀",
                        "🎃",
                        "🙈",
                        "😇",
                        "😨",
                        "🤝",
                        "✍",
                        "🤗",
                        "🫡",
                        "🎅",
                        "🎄",
                        "☃",
                        "💅",
                        "🤪",
                        "🗿",
                        "🆒",
                        "💘",
                        "🙉",
                        "🦄",
                        "😘",
                        "💊",
                        "🙊",
                        "😎",
                        "👾",
                        "🤷\u{200d}♂",
                        "🤷",
                        "🤷\u{200d}♀",
                        "😡",
                        "😂",
                        "😮",
                    ]
                    .iter()
                    .enumerate()
                    .map(|(i, e)| {
                        // `TDR_DEMO_REACTIONS=anim`: the first ones get the demo
                        // animations as their select, appear and effect ones.
                        let doc = |k: usize| {
                            let anim = std::env::var("TDR_DEMO_REACTIONS").as_deref() == Ok("anim");
                            match demo_custom_emoji(
                                DEMO_CUSTOM_EMOJI[k % DEMO_CUSTOM_EMOJI.len()].0,
                            ) {
                                Some(Update::CustomEmoji { doc, .. }) if anim && i < 6 => Some(doc),
                                _ => None,
                            }
                        };
                        tdr_data::reactions::Available {
                            emoticon: (*e).to_string(),
                            title: String::new(),
                            premium: false,
                            inactive: false,
                            center: None,
                            select: doc(i),
                            appear: doc(i + 1),
                            activate: None,
                            effect: None,
                            around: doc(1),
                        }
                    })
                    .collect();
                    *REACTION_ORDER.lock().unwrap() =
                        list.iter().map(|r| r.emoticon.clone()).collect();
                    let top = [
                        "👍", "❤", "🔥", "🥰", "👏", "😁", "🤔", "🤯", "😱", "🎉", "🤩",
                    ]
                    .iter()
                    .map(|e| describe::ReactionKey::Emoji((*e).to_string()))
                    .collect();
                    // Saved Messages: the default tags and one of ours named.
                    let tags: Vec<describe::ReactionKey> = ["❤", "👍", "🔥", "🎉", "⭐", "👀"]
                        .iter()
                        .map(|e| describe::ReactionKey::Emoji((*e).to_string()))
                        .collect();
                    let my_tags = vec![tdr_data::reactions::SavedTag {
                        key: describe::ReactionKey::Emoji("❤".into()),
                        title: Some("Important".into()),
                        count: 3,
                    }];
                    let _ = up_tx.send(Update::AvailableReactions {
                        list,
                        top,
                        recent: Vec::new(),
                        tags,
                        my_tags,
                    });
                    continue;
                }
                Command::LoadSavedTags => {}
                Command::LoadPremium => {
                    let option =
                        |months, amount| (months, "USD".to_string(), amount, String::new());
                    let _ = up_tx.send(Update::PremiumOptions(tdr_data::premium::options_of(&[
                        option(24, 4799),
                        option(12, 2999),
                        option(1, 499),
                    ])));
                }
                Command::OpenPremiumBot(_) => {
                    let _ = up_tx.send(Update::Toast("Can't open the Premium bot now.".into()));
                }
                Command::ToggleReaction { peer, msg_id, key } => {
                    let current = demo_reacted
                        .get(&(peer.id, msg_id))
                        .cloned()
                        .unwrap_or_else(|| {
                            history
                                .iter()
                                .find(|m| m.id == msg_id)
                                .and_then(|m| demo_reactions(peer.id, m))
                        });
                    let toggled = if peer.id == 3 {
                        demo_toggle_tag(current, &key)
                    } else {
                        demo_toggle(current, &key, peer.id == 1)
                    };
                    demo_reacted.insert((peer.id, msg_id), toggled);
                }
                Command::LoadEmojiGroups => {
                    let group = |title: &str, icon: usize, emoticons: &[&str]| {
                        tdr_data::emoji_sets::EmojiGroup {
                            title: title.into(),
                            icon: DEMO_CUSTOM_EMOJI[icon].0,
                            emoticons: emoticons.iter().map(|e| (*e).to_string()).collect(),
                            premium: false,
                        }
                    };
                    let _ = up_tx.send(Update::EmojiGroups(vec![
                        group("Greetings", 0, &["👋", "🤝", "🙂"]),
                        group("Celebrate", 1, &["🎉", "🥳", "🎂"]),
                        group("Wow", 2, &["😮", "🤩", "💎"]),
                        group("Robots", 3, &["🤖", "👾"]),
                        // More than the pill holds: the strip scrolls and is cut.
                        group("Hearts", 1, &["❤", "💕"]),
                        group("Party", 0, &["🎉", "🎊"]),
                        group("Gems", 2, &["💎", "💍"]),
                        group("Aliens", 3, &["👽", "👾"]),
                        group("Hands", 0, &["👍", "👏"]),
                        group("Cakes", 1, &["🎂", "🍰"]),
                    ]));
                }
                Command::LoadCustomEmoji(ids) => {
                    for id in ids {
                        let _ = up_tx
                            .send(demo_custom_emoji(id).unwrap_or(Update::CustomEmojiFailed(id)));
                    }
                }
                // Every demo video plays the test pattern of `tdr-webm`'s tests;
                // Daniel's video "streams" for seven seconds first (the radial).
                Command::StreamVideo { loc, .. } => {
                    let sent = send_files::demo_file(&loc);
                    if let Some(file) = sent.or_else(|| player::demo_file(&loc)) {
                        let key = loc.key();
                        let _ = up_tx.send(Update::VideoStream { key, file });
                        continue;
                    }
                    // (One of a phone, turned, saved on the disk.)
                    if matches!(loc, tdr_data::media::FileLoc::Demo { id: 5204, .. }) {
                        let path = crate::data_dir().join("demo-phone.mp4");
                        let bytes = include_bytes!("../../../webm/tests/data/phone.mp4");
                        let saved = std::fs::write(&path, bytes);
                        if let Ok(file) =
                            saved.and_then(|()| crate::stream::StreamFile::open(&path))
                        {
                            let key = loc.key();
                            let _ = up_tx.send(Update::VideoStream { key, file });
                        }
                        continue;
                    }
                    // (Daniel's: twenty seconds with a clock and a sound.)
                    let long = matches!(
                        loc,
                        tdr_data::media::FileLoc::Demo {
                            id: 520 | 5202 | 5203,
                            ..
                        }
                    );
                    let bytes = if long {
                        include_bytes!("../../../webm/tests/data/sound.mp4").to_vec()
                    } else {
                        include_bytes!("../../../webm/tests/data/test.mp4").to_vec()
                    };
                    let slow = matches!(loc, tdr_data::media::FileLoc::Demo { id: 520 | 5202, .. });
                    // (The radial repaints the window meanwhile.)
                    let file = if slow {
                        let file = crate::stream::StreamFile::new(bytes.len());
                        let later = file.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(std::time::Duration::from_secs(7));
                            later.put(0, &bytes);
                        });
                        file
                    } else {
                        crate::stream::StreamFile::complete(bytes)
                    };
                    let _ = up_tx.send(Update::VideoStream {
                        key: loc.key(),
                        file,
                    });
                }
                // A click downloads a small made-up file in nine seconds, into
                // the demo's own folder.
                Command::Download {
                    loc,
                    origin,
                    save_as,
                } => {
                    let key = loc.key();
                    let found = demo_sent
                        .get(&origin.0)
                        .unwrap_or(&history)
                        .iter()
                        .find(|m| m.id == origin.1);
                    let doc = match found.and_then(|m| m.media_view.as_deref()) {
                        Some(tdr_data::media::MediaView::Document { doc, .. }) => {
                            Some(Arc::new(doc.clone()))
                        }
                        _ => None,
                    };
                    let name = doc.as_ref().map_or("photo.jpg".to_string(), |d| {
                        crate::downloads::document_name(d, 1_700_000_000)
                    });
                    let item = crate::downloads::DownloadItem {
                        started: chrono::Utc::now().timestamp_millis(),
                        key: key.clone(),
                        path: save_as.unwrap_or_else(|| demo_downloads_folder().join(name)),
                        size: doc.as_ref().map_or(0, |d| d.size.max(0) as u64),
                        peer: origin.0,
                        msg_id: origin.1,
                        doc: doc.clone(),
                        message: found.cloned().map(Arc::new),
                    };
                    let (tx, list, cancelled) = (
                        up_tx.clone(),
                        demo_downloads.clone(),
                        demo_download_cancelled.clone(),
                    );
                    cancelled.lock().unwrap().remove(&key);
                    let photo = doc.is_none();
                    if !photo {
                        let _ = up_tx.send(Update::DownloadStarted(item.clone()));
                    }
                    std::thread::spawn(move || {
                        for step in 1..=30u64 {
                            if photo {
                                break;
                            }
                            std::thread::sleep(std::time::Duration::from_millis(300));
                            if cancelled.lock().unwrap().contains(&key) {
                                return;
                            }
                            let _ = tx.send(Update::MediaProgress {
                                key: key.clone(),
                                loaded: (item.size * step / 30) as usize,
                            });
                        }
                        if let Some(dir) = item.path.parent() {
                            let _ = std::fs::create_dir_all(dir);
                        }
                        let _ = std::fs::write(&item.path, b"A file of the demo.");
                        let _ = tx.send(Update::DocumentState {
                            key,
                            loaded: true,
                            path: Some(item.path.clone()),
                        });
                        if !photo {
                            list.lock().unwrap().insert(0, item.clone());
                            let _ = tx.send(Update::DownloadDone(item));
                        }
                    });
                }
                Command::CancelDownload(key) => {
                    demo_download_cancelled.lock().unwrap().insert(key.clone());
                    let _ = up_tx.send(Update::DownloadGone {
                        key: key.clone(),
                        failed: false,
                    });
                    let _ = up_tx.send(Update::DocumentState {
                        key,
                        loaded: false,
                        path: None,
                    });
                }
                Command::LoadDownloads => {
                    let list = demo_downloads.lock().unwrap().clone();
                    let _ = up_tx.send(Update::Downloads(list));
                }
                Command::DeleteDownloads(started) => {
                    let mut list = demo_downloads.lock().unwrap();
                    for item in list.iter().filter(|i| started.contains(&i.started)) {
                        let _ = std::fs::remove_file(&item.path);
                        let _ = up_tx.send(Update::DocumentState {
                            key: item.key.clone(),
                            loaded: false,
                            path: None,
                        });
                    }
                    list.retain(|i| !started.contains(&i.started));
                    let _ = up_tx.send(Update::Downloads(list.clone()));
                }
                // The demo's even files are downloaded, and so are those the
                // rules download by themselves.
                Command::LoadDocument { loc, autoload, .. } => {
                    let key = loc.key();
                    let odd =
                        matches!(loc, tdr_data::media::FileLoc::Demo { id, .. } if id % 2 == 1);
                    if autoload && odd {
                        // An odd file the rules download: on its way for seven
                        // seconds (the radial and the progress).
                        let _ = up_tx.send(Update::MediaProgress {
                            key: key.clone(),
                            loaded: 600 * 1024,
                        });
                        let tx = up_tx.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(std::time::Duration::from_secs(7));
                            let _ = tx.send(Update::DocumentState {
                                key,
                                loaded: true,
                                path: None,
                            });
                        });
                    } else {
                        let loaded = autoload || !odd;
                        let _ = up_tx.send(Update::DocumentState {
                            key,
                            loaded,
                            path: None,
                        });
                    }
                }
                Command::LoadMedia(loc, _) => {
                    let key = loc.key();
                    match loc {
                        tdr_data::media::FileLoc::Demo { id, w, h } => {
                            let (image, size) = demo_picture(id, w, h);
                            let _ = up_tx.send(Update::MediaImage { key, image, size });
                        }
                        tdr_data::media::FileLoc::Map { w, h, .. } => {
                            let (image, size) = demo_picture(640, w, h);
                            let _ = up_tx.send(Update::MediaImage { key, image, size });
                        }
                        _ => {
                            let _ = up_tx.send(Update::MediaFailed(key));
                        }
                    }
                }
                Command::LoadStatuses => {
                    let ids: Vec<i64> = DEMO_CUSTOM_EMOJI.iter().map(|e| e.0).collect();
                    let own = tdr_data::emoji_sets::StatusChoice::custom;
                    let _ = up_tx.send(Update::Statuses(tdr_data::emoji_sets::StatusLists {
                        colored: ids.iter().take(2).copied().collect(),
                        recent: ids.iter().rev().take(4).copied().collect(),
                        collectibles: ids.iter().skip(3).take(2).copied().map(own).collect(),
                        defaults: ids,
                    }));
                }
                Command::SetEmojiStatus { choice, .. } => {
                    me.badge = match choice {
                        Some(choice) => PeerBadge::Status {
                            id: choice.document(),
                            verified: false,
                        },
                        None => PeerBadge::Premium,
                    };
                    let _ = up_tx.send(Update::Me(me.clone()));
                }
                Command::LoadGiftBoxes => {
                    let ids = DEMO_CUSTOM_EMOJI.iter().map(|e| e.0).collect();
                    let boxes = tdr_data::gift_message::GiftBoxes::demo(ids);
                    let _ = up_tx.send(Update::GiftBoxes(boxes));
                }
                Command::LoadDice(_) | Command::ToggleTodo { .. } => {}
                Command::LoadGreetings => {
                    let _ = up_tx.send(Update::Greetings(vec![stickers::DEMO_STICKERS.start]));
                }
                Command::GiveawayInfo { .. } => {
                    let _ = up_tx.send(Update::GiveawayInfo(Some(card::GiveawayInfo {
                        title: "Giveaway ended",
                        plate: Some(("You didn't win a prize in this giveaway.".into(), false)),
                        text: vec![
                            "This giveaway was sponsored by the admins of **Telegram Tips**, who \
                             acquired **5,000 Stars** for its followers."
                                .into(),
                            "On **December 31**, Telegram automatically selected 100 random \
                             subscribers of **Telegram Tips** and other listed groups and channels."
                                .into(),
                        ],
                        cancelled: None,
                    })));
                }
                Command::LoadAnimatedEmoji => {
                    // The demo's animations stand for a few emoji.
                    let list = [("❤", 1usize), ("👋", 0)]
                        .iter()
                        .filter_map(|(e, k)| match demo_custom_emoji(DEMO_CUSTOM_EMOJI[*k].0) {
                            Some(Update::CustomEmoji { doc, .. }) => Some(((*e).to_string(), doc)),
                            _ => None,
                        })
                        .collect();
                    let _ = up_tx.send(Update::AnimatedEmoji(list));
                }
                Command::LoadOlder(_) if older_left > 0 => {
                    let first = history.first().map_or(1000, |m| m.id);
                    let first_date = history.first().map_or(start, |m| m.date);
                    let page: Vec<MessageItem> = (1..=20)
                        .rev()
                        .map(|k| {
                            let date = first_date - k * 3 * 3600;
                            MessageItem {
                                id: first - k,
                                out: k % 3 == 0,
                                text: format!("Older message #{}", older_left - 20 + k),
                                media: None,
                                service_names: Vec::new(),
                                service: None,
                                edited: false,
                                sending: false,
                                read: (k % 3 == 0).then_some(true),
                                time: present::message_time(date),
                                date,
                                sender: None,
                                author: demo_author(k % 3 == 0),
                                forwarded: None,
                                original: None,
                                invert_media: false,
                                views_text: None,
                                via: None,
                                badge: None,
                                media_unread: false,
                                community: None,
                                gift: None,
                                card: None,
                                call: None,
                                pinned: false,
                                markup: None,
                                entities: Vec::new(),
                                forward_date: None,
                                edit_date: None,
                                perms: MessagePerms::default(),
                                post: None,
                                reply: None,
                                thread_root: None,
                                media_view: None,
                                grouped_id: None,
                                reactions: None,
                            }
                        })
                        .collect();
                    older_left -= 20;
                    history.splice(0..0, page);
                }
                Command::LoadOlder(_) => {}
                // `TDR_DEMO_SEND_FAIL=1`: nothing is sent, as with a server error.
                Command::Send {
                    peer,
                    text,
                    entities,
                    typed,
                    ..
                } if std::env::var_os("TDR_DEMO_SEND_FAIL").is_some() => {
                    let _ = up_tx.send(Update::Toast("Not sent: demo".into()));
                    let _ = up_tx.send(Update::SendFailed {
                        peer,
                        text: Some(FailedText {
                            text,
                            entities,
                            typed,
                        }),
                    });
                }
                Command::DeleteDays { .. } => {}
                Command::Delete { peer, ids, .. } => {
                    let _ = up_tx.send(Update::Deleted {
                        peer,
                        ids: ids.clone(),
                    });
                    demo_deleted.extend(ids.into_iter().map(|id| (peer, id)));
                }
                Command::Edit {
                    peer,
                    id,
                    text,
                    entities,
                    change,
                } => {
                    send_files::demo_change(peer, id, &change);
                    let new = message_text(&text, &describe_entities(&entities));
                    demo_edited.insert((peer, id), new);
                    let _ = up_tx.send(Update::Edited {
                        peer,
                        id,
                        error: None,
                    });
                }
                Command::Forward {
                    to, forward, toast, ..
                } => {
                    for id in &forward.ids {
                        let Some(m) = demo_sent
                            .get(&forward.from)
                            .and_then(|l| l.iter().find(|m| m.id == *id))
                        else {
                            continue;
                        };
                        next_id += 1;
                        let now = Local::now().timestamp() as i32;
                        let name = m.sender.as_ref().map(|(n, _)| n.clone());
                        let name = name.unwrap_or_else(|| {
                            if m.out { "Alex Morgan" } else { "Bob Smith" }.into()
                        });
                        demo_forwarded.push((
                            to,
                            MessageItem {
                                id: next_id,
                                out: true,
                                read: Some(false),
                                date: now,
                                time: present::message_time(now),
                                sender: None,
                                author: demo_author(true),
                                reply: None,
                                post: None,
                                edited: false,
                                pinned: false,
                                perms: MessagePerms {
                                    mine: true,
                                    ..Default::default()
                                },
                                grouped_id: m.grouped_id.map(|g| g + i64::from(next_id - id)),
                                // Our own from Saved Messages come without a name
                                // (`computeDropForwardedInfo`).
                                forwarded: (!forward.drop_author
                                    && (forward.from != PeerKey::user(3) || m.forwarded.is_some()))
                                .then(|| {
                                    m.forwarded.clone().unwrap_or(ForwardLine {
                                        link: None,
                                        name,
                                        author: Some(m.author.clone()),
                                        story: false,
                                    })
                                }),
                                text: match &m.media_view {
                                    Some(_) if forward.drop_captions => String::new(),
                                    _ => m.text.clone(),
                                },
                                ..m.clone()
                            },
                        ));
                    }
                    if let Some(text) = toast {
                        let _ = up_tx.send(Update::Toast(text));
                    }
                }
                Command::ForwardTargets => {
                    let mut list: Vec<DialogItem> = dialogs
                        .iter()
                        .filter(|d| d.compose == Compose::Field)
                        .cloned()
                        .collect();
                    if let Some(at) = list.iter().position(|d| d.peer == PeerKey::user(3)) {
                        list[..=at].rotate_right(1);
                    }
                    let some = list.iter().step_by(2).map(|d| d.peer).collect();
                    let _ = up_tx.send(Update::ForwardTargets {
                        list,
                        folders: HashMap::from([(1, some)]),
                    });
                    continue;
                }
                Command::Share { toast, .. } => {
                    let _ = up_tx.send(Update::Toast(toast));
                }
                Command::PostLink { id, .. } => {
                    let link = format!("https://t.me/telegramtips/{id}");
                    let _ = up_tx.send(Update::PostLink(link));
                }
                Command::ShareTopics(peer) => {
                    let _ = up_tx.send(Update::ShareTopics {
                        peer,
                        topics: demo_topics(),
                    });
                }
                Command::Send {
                    peer,
                    text,
                    entities,
                    reply_to,
                    ..
                } => {
                    next_id += 1;
                    let reply = reply_to.and_then(|r| {
                        let m = demo_sent.get(&peer)?.iter().find(|m| m.id == r.msg_id)?;
                        let quote = r.quote.is_some();
                        Some(ReplyLine {
                            peer,
                            msg_id: m.id,
                            name: if m.out { "Alex Morgan" } else { "Bob Smith" }.into(),
                            color: Some(m.author.color),
                            text: r.quote.map_or_else(|| m.text.clone(), |q| q.text),
                            quote,
                            image: None,
                            type_icon: None,
                            accent: 0,
                            custom: Vec::new(),
                            missing: false,
                            multiline: quote,
                            peer_icon: None,
                            group: None,
                        })
                    });
                    let mut item = local_echo(next_id, &text, &entities, demo_author(true), reply);
                    item.sending = false;
                    history.push(item);
                }
                // The demo's upload takes three seconds (the local copy's
                // radial), then the message comes.
                Command::SendRecorded {
                    peer,
                    media,
                    reply_to,
                    progress_key: Some(key),
                } => {
                    if demo_cancelled.remove(&key) {
                        continue;
                    }
                    play_recorded(&up_tx, &media, &Some(key.clone()));
                    let (tx, back) = (up_tx.clone(), self_cmd.clone());
                    std::thread::spawn(move || {
                        let size = media.file().0.len();
                        for step in 1..=10 {
                            std::thread::sleep(Duration::from_millis(300));
                            let _ = tx.send(Update::MediaProgress {
                                key: key.clone(),
                                loaded: size * step / 10,
                            });
                        }
                        if let Some(back) = back.upgrade() {
                            let _ = back.send(Command::SendUploaded {
                                peer,
                                media,
                                file: tdr_data::Uploaded::demo(),
                                reply_to,
                                progress_key: Some(key),
                            });
                        }
                    });
                }
                Command::Stickers(stickers::Request::Send(sending)) => {
                    next_id += 1;
                    let (caption, entities) = match &sending.what {
                        tdr_data::stickers::Outgoing::Document {
                            caption, entities, ..
                        } => (caption.as_str(), entities.as_slice()),
                        _ => ("", &[][..]),
                    };
                    let mut item = local_echo(next_id, caption, entities, demo_author(true), None);
                    item.sending = false;
                    item.media_view = Some(Arc::new(match &sending.view {
                        tdr_data::media::MediaView::Dice { emoji, .. } => {
                            tdr_data::media::MediaView::Dice {
                                emoji: emoji.clone(),
                                value: 1 + next_id % 6,
                            }
                        }
                        view => view.clone(),
                    }));
                    history.push(item);
                }
                Command::SendFiles(request) => {
                    let out = (&mut history, &mut next_id);
                    if !send_files::demo(request, &mut sending_files, out, &self_cmd, &up_tx) {
                        continue;
                    }
                }
                Command::Stickers(request) => {
                    for answer in stickers::demo(request) {
                        let _ = up_tx.send(Update::Stickers(answer));
                    }
                    continue;
                }
                Command::SendRecorded { media, .. } => {
                    next_id += 1;
                    let mut item = local_echo(next_id, "", &[], demo_author(true), None);
                    item.sending = false;
                    item.media_view = Some(Arc::new(recorded_view(
                        900_000 + i64::from(next_id),
                        &media,
                    )));
                    history.push(item);
                }
                Command::SendUploaded {
                    peer,
                    media,
                    reply_to,
                    progress_key,
                    ..
                } => {
                    if !progress_key.is_some_and(|k| demo_cancelled.remove(&k))
                        && let Some(back) = self_cmd.upgrade()
                    {
                        let _ = back.send(Command::SendRecorded {
                            peer,
                            media,
                            reply_to,
                            progress_key: None,
                        });
                    }
                }
                Command::CancelUpload { key } if sending_files.cancel(&key) => {}
                Command::CancelUpload { key } => {
                    demo_cancelled.insert(key);
                }
                Command::RecordedFailed { peer } => {
                    let _ = up_tx.send(Update::SendFailed { peer, text: None });
                }
                Command::SendAction { .. } => {}
                Command::AiCompose { serial, request } => {
                    let tx = up_tx.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(1200));
                        let _ = tx.send(Update::AiComposed {
                            serial,
                            result: Ok(demo_ai_composed(&request)),
                        });
                    });
                }
                Command::AiTones => {
                    let _ = up_tx.send(Update::AiTones(demo_ai_tones(&demo_tones)));
                }
                Command::AiCreateTone {
                    title,
                    prompt,
                    emoji_id,
                    ..
                } => {
                    let tone = tdr_data::ai_compose::Tone {
                        id: 7000 + demo_tones.len() as i64,
                        access_hash: 1,
                        slug: title.to_lowercase(),
                        title,
                        emoji_id,
                        prompt,
                        creator: true,
                        ..Default::default()
                    };
                    demo_tones.push(tone.clone());
                    let _ = up_tx.send(Update::AiToneCreated(Ok(tone)));
                    let _ = up_tx.send(Update::AiTones(demo_ai_tones(&demo_tones)));
                }
                Command::AiRemoveTone(tone) => {
                    demo_tones.retain(|t| t.id != tone.id);
                    let _ = up_tx.send(Update::AiTones(demo_ai_tones(&demo_tones)));
                }
                Command::AiUpdateTone {
                    tone,
                    title,
                    prompt,
                    emoji_id,
                    display_author,
                } => {
                    // The demo has no user of its own to link to.
                    let _ = display_author;
                    let updated = tdr_data::ai_compose::Tone {
                        title,
                        prompt,
                        emoji_id,
                        ..tone
                    };
                    for t in &mut demo_tones {
                        if t.id == updated.id {
                            *t = updated.clone();
                        }
                    }
                    let _ = up_tx.send(Update::AiToneUpdated(Ok(updated)));
                    let _ = up_tx.send(Update::AiTones(demo_ai_tones(&demo_tones)));
                }
                Command::AiResolveTone(slug) => {
                    let found = demo_tones
                        .iter()
                        .find(|t| t.slug == slug)
                        .cloned()
                        .or_else(|| (slug == "pirate").then(demo_pirate_tone));
                    let tx = up_tx.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(400));
                        let _ = tx.send(Update::AiToneResolved {
                            slug,
                            result: Ok(found),
                        });
                    });
                }
                Command::AiToneExample { serial, num, .. } => {
                    let tx = up_tx.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(1500));
                        let _ = tx.send(Update::AiToneExample {
                            serial,
                            result: Ok(demo_pirate_example(num)),
                        });
                    });
                }
                Command::AiSaveTone(tone) => {
                    if !demo_tones.iter().any(|t| t.id == tone.id) {
                        demo_tones.push(tone.clone());
                    }
                    let _ = up_tx.send(Update::AiToneSaved(Ok(tone)));
                    let _ = up_tx.send(Update::AiTones(demo_ai_tones(&demo_tones)));
                }
            }
            // Replies: two of the first messages answer earlier ones.
            let n = count as usize;
            for (at, to) in [
                (n.saturating_sub(1), n.saturating_sub(4)),
                (n.saturating_sub(3), n.saturating_sub(6)),
            ] {
                if at < n && to < n && at != to && history[to].service.is_none() {
                    let target = history[to].clone();
                    let name = if target.out {
                        "Alex Morgan"
                    } else {
                        "Bob Smith"
                    };
                    history[at].reply = Some(ReplyLine {
                        peer: PeerKey::user(1),
                        msg_id: target.id,
                        name: name.into(),
                        color: Some(target.author.color),
                        text: target.text.lines().next().unwrap_or("").to_string(),
                        quote: false,
                        image: None,
                        type_icon: None,
                        accent: 0,
                        custom: Vec::new(),
                        missing: false,
                        multiline: false,
                        peer_icon: None,
                        group: None,
                    });
                }
            }
            for i in 0..9 {
                // Daniel's chat shows the media.
                let mut messages = if i + 1 == 7 {
                    demo_media_history(today(9, 0))
                } else {
                    history.clone()
                };
                if i + 1 == 1 && std::env::args().any(|a| a == "--gifts") {
                    let like = messages.iter().rev().find(|m| m.service.is_none()).cloned();
                    let last = messages.iter().map(|m| m.id).max().unwrap_or(0);
                    for (n, (text, card)) in gift_message::demo(last + 1, today(12, 0))
                        .into_iter()
                        .enumerate()
                    {
                        // Alice's name opens the profile and has an emoji.
                        let (own, other) = (PeerKey::user(1), "Alice Johnson\u{1f460}");
                        let name = marked(own, other);
                        let (text, service_names) = split_names(&text.replace("Alice", &name));
                        messages.extend(like.clone().map(|m| MessageItem {
                            service_names,
                            id: last + 1 + n as i32,
                            text: String::new(),
                            entities: Vec::new(),
                            media: None,
                            media_view: None,
                            grouped_id: None,
                            reply: None,
                            reactions: None,
                            service: Some(text),
                            gift: Some(Arc::new(card)),
                            ..m
                        }));
                    }
                }
                if i + 1 == 1
                    && std::env::args().any(|a| a == "--cards")
                    && let Some(like) = messages.iter().rev().find(|m| !m.out).cloned()
                {
                    let media = demo_media_history(today(9, 0));
                    let first = messages.iter().map(|m| m.id).max().unwrap_or(0) + 1;
                    messages.extend(demo_cards::messages(first, &like, &media));
                }
                if i + 1 == 1
                    && let Some(kind) = std::env::args()
                        .find_map(|a| Some(a.strip_prefix("--greeting=")?.to_string()))
                {
                    let author = demo_author(false);
                    messages = match kind.as_str() {
                        "bot" => {
                            let media = demo_media_history(today(9, 0));
                            let photo = (media.iter())
                                .filter_map(|m| m.media_view.as_deref())
                                .find(|v| matches!(v, tdr_data::media::MediaView::Photo { .. }));
                            vec![about::demo_bot(&author, photo.cloned())]
                        }
                        n => about::demo_person(&author, "Alice", n.parse().unwrap_or(0)),
                    };
                }
                // Groups (Rust Developers, Weekend Hiking, Design Team) show sender names.
                if matches!(i + 1, 2 | 6 | 8) {
                    for m in messages
                        .iter_mut()
                        .filter(|m| !m.out && m.service.is_none())
                    {
                        m.sender = Some(("Bob Smith".into(), m.author.color));
                    }
                }
                if dialogs.get(i as usize).is_some_and(|d| d.is_replies) {
                    demo_as_replies(&mut messages);
                }
                // Saved Messages: incoming ones are forwards from Alice's chat, one
                // of them saved from Bob (a forward of a forward).
                if i + 1 == 3 {
                    for (k, m) in messages
                        .iter_mut()
                        .enumerate()
                        .filter(|(_, m)| !m.out && m.service.is_none())
                    {
                        m.original = Some((PeerKey::user(1), m.id));
                        m.author = demo_author(false);
                        m.sender = Some(("Bob Smith".into(), m.author.color));
                        if k % 2 == 0 {
                            m.forwarded = Some(ForwardLine {
                                link: None,
                                name: "Alice Johnson".into(),
                                author: Some(Author {
                                    key: Some(PeerKey::user(1)),
                                    initials: "AJ".into(),
                                    color: color_index(1),
                                    photo: None,
                                    verification: None,
                                    badge: PeerBadge::None,
                                }),
                                story: false,
                            });
                        }
                    }
                }
                // The channel (Telegram Tips): posts with views, a signature and
                // comments on some.
                if dialogs
                    .get(i as usize)
                    .is_some_and(|d| d.kind == ChatKind::Channel)
                {
                    let name = dialogs[i as usize].name.clone();
                    let color = dialogs[i as usize].color;
                    for (k, m) in messages
                        .iter_mut()
                        .enumerate()
                        .filter(|(_, m)| m.service.is_none())
                    {
                        m.out = false;
                        m.read = None;
                        m.sender = Some((name.clone(), color));
                        m.author = Author {
                            key: Some(PeerKey::user(i + 1)),
                            initials: initials(&name),
                            color,
                            photo: None,
                            verification: None,
                            badge: PeerBadge::None,
                        };
                        m.post = Some(Post {
                            views: Some(present::count_short([12, 987, 12_345, 1_234_567][k % 4])),
                            signature: (k % 5 == 1).then(|| "Alice".to_string()),
                            comments: match k % 3 {
                                0 => Some(present::comments_text(3)),
                                1 => Some(present::comments_text(0)),
                                _ => None,
                            },
                            repliers: if k % 3 == 0 {
                                vec![demo_author(false), demo_author(true)]
                            } else {
                                Vec::new()
                            },
                            discussion: Some(PeerKey::user(2)),
                            comments_small: (k % 3 == 0).then(|| "3".to_string()),
                        });
                    }
                    // The last post is an article, the one before three tracks.
                    let mut last = messages.iter_mut().rev().filter(|m| m.service.is_none());
                    let article = last.next();
                    let tracks = demo_media_history(today(9, 0));
                    let tracks = tracks
                        .into_iter()
                        .rev()
                        .filter(|m| m.grouped_id == Some(80));
                    for (m, track) in last.zip(tracks) {
                        (m.text, m.entities) = (String::new(), Vec::new());
                        (m.media, m.media_view) = (track.media, track.media_view);
                        m.grouped_id = Some(80);
                        m.reply = None;
                    }
                    if let Some(m) = article {
                        let has = |a: &str| std::env::args().any(|own| own == a);
                        let rtl = has("--article=rtl");
                        let flat = if rtl {
                            crate::demo_article::rtl()
                        } else if has("--article=math") {
                            crate::demo_article::formulas()
                        } else {
                            crate::demo_article::flat()
                        };
                        m.out = rtl;
                        let article_id = m.id;
                        if rtl {
                            m.post = None;
                        }
                        (m.text, m.entities) = message_text(&flat.text, &flat.entities);
                        (m.media, m.media_view) = (None, None);
                        if rtl {
                            for m in messages
                                .iter_mut()
                                .filter(|m| m.id % 2 == 0 && m.id != article_id)
                            {
                                m.text = "שלום, Alice! נפגש ב־18:30 ליד התחנה, ואז נלך אל \
                                          הנמל ונראה את הסירות.\nOne line in English."
                                    .into();
                                m.entities = Vec::new();
                            }
                        }
                    }
                }
                let peer = PeerKey::user(i + 1);
                messages.extend(
                    demo_forwarded
                        .iter()
                        .filter(|(p, _)| *p == peer)
                        .map(|(_, m)| m.clone()),
                );
                messages.sort_by_key(|m| m.id);
                messages.retain(|m| !demo_deleted.contains(&(peer, m.id)));
                let group = (dialogs.get(i as usize)).is_some_and(|d| d.kind == ChatKind::Group);
                if let Some(m) = (messages.iter_mut()).find(|m| group && m.service.is_some()) {
                    let card = community::demo_card(&dialogs, "Bob");
                    m.service = Some(card.text.iter().map(|(t, _)| t.as_str()).collect());
                    m.community = Some(card);
                }
                for m in &mut messages {
                    send_files::demo_changed(peer, m);
                    if let Some((text, entities)) = demo_edited.get(&(peer, m.id)) {
                        m.text = text.clone();
                        m.entities = entities.clone();
                        m.edited = true;
                    }
                    m.perms.mine |= m.out;
                    m.perms.editable = m.service.is_none()
                        && m.call.is_none()
                        && m.forwarded.is_none()
                        && editable_media(m.media_view.as_deref());
                    m.reactions = match demo_reacted.get(&(i + 1, m.id)) {
                        Some(r) => r.clone(),
                        None => demo_reactions(i + 1, m),
                    };
                }
                demo_sent.insert(peer, messages.clone());
                let _ = up_tx.send(Update::History {
                    peer,
                    messages,
                    complete: older_left == 0,
                    newer: false,
                    focus: focus
                        .filter(|(p, _)| *p == PeerKey::user(i + 1))
                        .map(|(_, id)| id),
                    thread: None,
                });
            }
            focus = None;
        }
    });
    (cmd_tx, up_rx)
}
