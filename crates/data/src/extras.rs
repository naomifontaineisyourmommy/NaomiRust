//! Small things messages need from the server besides their own content: a dice's
//! stickers, the usual greetings, forwarded stories, how a giveaway went.

use tdr_api::Client;
use tdr_storage::PeerKey;
use tdr_tl::{enums, functions, types};

use crate::media::MediaView;
use crate::{Applied, Result, Sync, convert};

/// The stickers of a dice's values (`DicePack::applySet`): 0 is while it turns. A slot
/// machine's are parts of the picture by their place in the set.
pub async fn dice(
    client: &Client,
    emoticon: &str,
) -> Result<(Vec<(i32, i64)>, Vec<enums::Document>)> {
    let answer = client
        .invoke(&functions::messages::GetStickerSet {
            stickerset: enums::InputStickerSet::Dice(Box::new(types::InputStickerSetDice {
                emoticon: emoticon.into(),
            })),
            hash: 0,
        })
        .await?;
    let enums::messages::StickerSet::StickerSet(set) = answer else {
        return Ok(Default::default());
    };
    let list = if emoticon == "🎰" {
        (set.documents.iter())
            .filter_map(|d| match d {
                enums::Document::Document(d) => Some(d.id),
                _ => None,
            })
            .zip(0..)
            .map(|(id, i)| (i, id))
            .collect()
    } else {
        let mut list = Vec::new();
        for pack in &set.packs {
            let enums::StickerPack::StickerPack(pack) = pack;
            if let Some(value) = dice_value(&pack.emoticon) {
                list.extend(pack.documents.iter().take(1).map(|id| (value, *id)));
            }
        }
        list
    };
    Ok((list, set.documents.clone()))
}

fn dice_value(emoticon: &str) -> Option<i32> {
    match emoticon.chars().next()? {
        '#' => Some(0),
        ch => (ch.to_digit(10).map(|d| d as i32)).filter(|d| (1..=6).contains(d)),
    }
}

/// `ApiWrap::premium().helloStickers()`.
pub async fn greetings(client: &Client) -> Result<Vec<enums::Document>> {
    let answer = client
        .invoke(&functions::messages::GetStickers {
            emoticon: "👋⭐️".into(),
            hash: 0,
        })
        .await?;
    Ok(match answer {
        enums::messages::Stickers::Stickers(s) => s.stickers,
        enums::messages::Stickers::NotModified => Vec::new(),
    })
}

/// What forwarded stories show; `None` for one that is gone.
pub async fn stories(
    client: &Client,
    peer: enums::InputPeer,
    ids: &[i32],
) -> Result<Vec<(i32, Option<MediaView>)>> {
    let answer = client
        .invoke(&functions::stories::GetStoriesByID {
            peer,
            id: ids.to_vec(),
        })
        .await?;
    let enums::stories::Stories::Stories(answer) = answer;
    Ok((ids.iter())
        .map(|id| {
            let media = answer.stories.iter().find_map(|s| match s {
                enums::StoryItem::StoryItem(s) if s.id == *id => crate::media::media_view(&s.media),
                _ => None,
            });
            (*id, media)
        })
        .collect())
}

pub async fn giveaway_info(
    client: &Client,
    peer: enums::InputPeer,
    msg_id: i32,
) -> Result<enums::payments::GiveawayInfo> {
    Ok(client
        .invoke(&functions::payments::GetGiveawayInfo { peer, msg_id })
        .await?)
}

impl Sync {
    /// Marks a task of a checklist as done or not (`TodoLists::toggleCompletion`).
    pub async fn toggle_todo(
        &mut self,
        peer: PeerKey,
        msg_id: i32,
        task: i32,
        done: bool,
    ) -> Result<Applied> {
        let access_hash = self.store.access_hash(peer)?;
        let Some(input) = convert::input_peer(peer, access_hash) else {
            return Ok(Applied::default());
        };
        let (completed, incompleted) = if done {
            (vec![task], Vec::new())
        } else {
            (Vec::new(), vec![task])
        };
        let updates = (self.client)
            .invoke(&functions::messages::ToggleTodoCompleted {
                peer: input,
                msg_id,
                completed,
                incompleted,
            })
            .await?;
        self.feed(updates).await
    }
}

#[cfg(test)]
mod tests {
    use super::dice_value;

    #[test]
    fn values_of_a_dice() {
        assert_eq!(dice_value("#️⃣"), Some(0));
        assert_eq!(dice_value("6️⃣"), Some(6));
        assert_eq!(dice_value("7️⃣"), None);
        assert_eq!(dice_value(""), None);
    }
}
