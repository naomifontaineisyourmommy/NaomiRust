//! Writing with AI (tdesktop's `Api::ComposeWithAi` and
//! `Data::AiComposeTones`): the styles ("tones") the account has
//! (`aicompose.getTones`), making one (`aicompose.createTone`), removing one,
//! and rewriting a text (`messages.composeMessageWithAI`: a style, a
//! translation or proofreading with the changes marked).

use tdr_api::Client;
use tdr_tl::{enums, functions, types};

use crate::{OutEntity, OutKind, Result};

/// A writing style (`Data::AiComposeTone`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tone {
    pub id: i64,
    pub access_hash: i64,
    pub slug: String,
    pub title: String,
    /// Its custom emoji (every style has one).
    pub emoji_id: i64,
    pub prompt: String,
    pub installs: i32,
    pub author_id: i64,
    pub creator: bool,
    /// One of the server's own styles, named by `default_type`.
    pub is_default: bool,
    pub default_type: String,
}

impl Tone {
    /// What a request names it by.
    pub fn as_ref(&self) -> ToneRef {
        if self.is_default {
            ToneRef::Default(self.default_type.clone())
        } else {
            ToneRef::Custom {
                id: self.id,
                access_hash: self.access_hash,
            }
        }
    }

    /// Its key among the tabs (`ResolveStyleDescriptor`'s id).
    pub fn key(&self) -> String {
        if self.is_default {
            self.default_type.clone()
        } else {
            self.id.to_string()
        }
    }
}

/// A style in a request (`ComposeWithAi::ToneRef`).
#[derive(Clone, Debug, PartialEq)]
pub enum ToneRef {
    Default(String),
    Custom { id: i64, access_hash: i64 },
}

impl ToneRef {
    fn input(&self) -> enums::InputAiComposeTone {
        match self {
            Self::Default(tone) => {
                enums::InputAiComposeTone::Default(Box::new(types::InputAiComposeToneDefault {
                    tone: tone.clone(),
                }))
            }
            Self::Custom { id, access_hash } => {
                enums::InputAiComposeTone::ID(types::InputAiComposeToneID {
                    id: *id,
                    access_hash: *access_hash,
                })
            }
        }
    }
}

/// `ComposeWithAi::Request`.
#[derive(Clone, Debug, Default)]
pub struct Request {
    pub text: String,
    pub entities: Vec<OutEntity>,
    pub proofread: bool,
    pub emojify: bool,
    /// A two-letter language code to translate to.
    pub translate_to: Option<String>,
    pub tone: Option<ToneRef>,
}

/// A change proofreading made (`DiffEntity`), in UTF-16 units of the diff's text.
#[derive(Clone, Debug, PartialEq)]
pub enum DiffKind {
    Insert,
    /// The text replaced `old`.
    Replace(String),
    Delete,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DiffEntity {
    pub offset: i32,
    pub length: i32,
    pub kind: DiffKind,
}

/// The text with what was removed kept and the changes marked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Diff {
    pub text: String,
    pub entities: Vec<DiffEntity>,
}

/// `ComposeWithAi::Result`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Composed {
    pub text: String,
    pub entities: Vec<OutEntity>,
    pub diff: Option<Diff>,
}

fn input_text(text: &str, entities: &[OutEntity]) -> enums::TextWithEntities {
    enums::TextWithEntities::TextWithEntities(Box::new(types::TextWithEntities {
        text: text.to_string(),
        entities: entities.iter().map(crate::out_entity).collect(),
    }))
}

/// The entities we keep of a result: formatting, links behind text and
/// custom emoji (`ParseTextWithEntities` minus the ones our field lacks).
fn out_entities(list: &[enums::MessageEntity]) -> Vec<OutEntity> {
    use enums::MessageEntity as E;
    list.iter()
        .filter_map(|e| {
            let (offset, length, kind) = match e {
                E::Bold(e) => (e.offset, e.length, OutKind::Bold),
                E::Italic(e) => (e.offset, e.length, OutKind::Italic),
                E::Underline(e) => (e.offset, e.length, OutKind::Underline),
                E::Strike(e) => (e.offset, e.length, OutKind::Strike),
                E::Spoiler(e) => (e.offset, e.length, OutKind::Spoiler),
                E::Code(e) => (e.offset, e.length, OutKind::Code),
                E::Pre(e) => (e.offset, e.length, OutKind::Pre(e.language.clone())),
                E::Blockquote(e) => (e.offset, e.length, OutKind::Blockquote),
                E::TextUrl(e) => (e.offset, e.length, OutKind::TextUrl(e.url.clone())),
                E::CustomEmoji(e) => (e.offset, e.length, OutKind::CustomEmoji(e.document_id)),
                _ => return None,
            };
            Some(OutEntity {
                offset,
                length,
                kind,
            })
        })
        .collect()
}

fn diff_of(text: &enums::TextWithEntities) -> Diff {
    let enums::TextWithEntities::TextWithEntities(t) = text;
    use enums::MessageEntity as E;
    Diff {
        text: t.text.clone(),
        entities: t
            .entities
            .iter()
            .filter_map(|e| match e {
                E::DiffInsert(d) => Some(DiffEntity {
                    offset: d.offset,
                    length: d.length,
                    kind: DiffKind::Insert,
                }),
                E::DiffReplace(d) => Some(DiffEntity {
                    offset: d.offset,
                    length: d.length,
                    kind: DiffKind::Replace(d.old_text.clone()),
                }),
                E::DiffDelete(d) => Some(DiffEntity {
                    offset: d.offset,
                    length: d.length,
                    kind: DiffKind::Delete,
                }),
                _ => None,
            })
            .collect(),
    }
}

/// `ComposeWithAi::request`: the rewritten text (and the marked changes of
/// proofreading).
pub async fn compose(client: &Client, request: &Request) -> Result<Composed> {
    let enums::messages::ComposedMessageWithAI::ComposedMessageWithAI(r) = client
        .invoke(&functions::messages::ComposeMessageWithAI {
            proofread: request.proofread,
            emojify: request.emojify,
            text: input_text(&request.text, &request.entities),
            translate_to_lang: request.translate_to.clone(),
            tone: request.tone.as_ref().map(ToneRef::input),
        })
        .await?;
    let enums::TextWithEntities::TextWithEntities(result) = &r.result_text;
    Ok(Composed {
        text: result.text.clone(),
        entities: out_entities(&result.entities),
        diff: r.diff_text.as_ref().map(diff_of),
    })
}

fn tone_of(tone: &enums::AiComposeTone) -> Tone {
    match tone {
        enums::AiComposeTone::Default(t) => Tone {
            title: t.title.clone(),
            emoji_id: t.emoji_id,
            is_default: true,
            default_type: t.tone.clone(),
            ..Default::default()
        },
        enums::AiComposeTone::AiComposeTone(t) => Tone {
            id: t.id,
            access_hash: t.access_hash,
            slug: t.slug.clone(),
            title: t.title.clone(),
            emoji_id: t.emoji_id.unwrap_or(0),
            prompt: t.prompt.clone().unwrap_or_default(),
            installs: t.installs_count.unwrap_or(0),
            author_id: t.author_id.unwrap_or(0),
            creator: t.creator,
            ..Default::default()
        },
    }
}

/// `AiComposeTones::refresh`: the styles, or `None` when they did not
/// change since `hash`.
pub async fn tones(client: &Client, hash: i64) -> Result<Option<(i64, Vec<Tone>)>> {
    let result: enums::aicompose::Tones = client
        .invoke(&functions::aicompose::GetTones { hash })
        .await?;
    Ok(match result {
        enums::aicompose::Tones::NotModified => None,
        enums::aicompose::Tones::Tones(t) => Some((t.hash, t.tones.iter().map(tone_of).collect())),
    })
}

/// `AiComposeTones::create` ("New Style").
pub async fn create_tone(
    client: &Client,
    title: &str,
    prompt: &str,
    emoji_id: i64,
    display_author: bool,
) -> Result<Tone> {
    let tone: enums::AiComposeTone = client
        .invoke(&functions::aicompose::CreateTone {
            display_author,
            emoji_id,
            title: title.to_string(),
            prompt: prompt.to_string(),
        })
        .await?;
    Ok(tone_of(&tone))
}

/// `AiComposeTones::remove`: deletes our own style, or removes another's
/// from the list.
pub async fn remove_tone(client: &Client, tone: &Tone) -> Result<()> {
    let input = tone.as_ref().input();
    if tone.creator {
        let _: bool = client
            .invoke(&functions::aicompose::DeleteTone { tone: input })
            .await?;
    } else {
        let _: bool = client
            .invoke(&functions::aicompose::SaveTone {
                tone: input,
                unsave: true,
            })
            .await?;
    }
    Ok(())
}
