//! Stories in the bridge: who has them, for the strip over the chat list and
//! the rings around userpics (`tdr_data::stories`; viewing them isn't here
//! yet).

use std::collections::HashMap;

use tdr_data::stories::{self, Counts, Loaded};

use super::*;

/// One userpic of the strip (`Dialogs::Stories::Element`).
#[derive(Debug, Clone, PartialEq)]
pub struct StoryEntry {
    pub peer: PeerKey,
    /// The short name ("My Story" for ours).
    pub name: String,
    pub initials: String,
    pub color: u8,
    pub photo: Option<(i64, i32)>,
    pub counts: Counts,
    /// Ours (`mine`, `skipSmall`); without stories it is the place to add one.
    pub mine: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct StoriesView {
    /// The strip, empty when nobody has stories.
    pub strip: Vec<StoryEntry>,
    /// The archive's (`StorySourcesList::Hidden`).
    pub hidden: Vec<StoryEntry>,
    /// How many archived peers have stories, how many of them unseen
    /// (`Folder::storiesCount`).
    pub archived: Counts,
    pub counts: HashMap<PeerKey, Counts>,
}

/// `lng_stories_my_name`.
const MY_STORY: &str = "My Story";

/// `Content::placeMyStoryFirst`: ours stands first, a place to add one when
/// there are others' stories and none of ours.
fn my_story_first(strip: &mut Vec<StoryEntry>, me: impl FnOnce() -> StoryEntry) {
    if strip.is_empty() {
        return;
    }
    match strip.iter().position(|e| e.mine) {
        Some(i) => strip[..=i].rotate_right(1),
        None => strip.insert(0, me()),
    }
}

fn archived_counts(hidden: &[StoryEntry]) -> Counts {
    Counts {
        total: hidden.len() as u32,
        unread: hidden.iter().filter(|e| e.counts.unread > 0).count() as u32,
        live: false,
    }
}

fn view(sync: &Sync) -> StoriesView {
    let store = sync.store();
    let me = PeerKey::user(Context::load(store).self_id);
    let entry = |peer: PeerKey, counts: Counts| {
        let row = store.peer(peer).ok().flatten();
        let info = row.as_ref().map(describe::peer_info).unwrap_or_default();
        let name = row.map(|r| r.name).unwrap_or_default();
        StoryEntry {
            peer,
            initials: initials_of(&name, &info),
            color: info.color.unwrap_or_else(|| color_index(peer.id)),
            photo: info.photo,
            name: if peer == me {
                MY_STORY.into()
            } else {
                info.first_name.filter(|n| !n.is_empty()).unwrap_or(name)
            },
            counts,
            mine: peer == me,
        }
    };
    let mut strip: Vec<_> = (sync.stories().list(false).into_iter())
        .map(|(peer, counts)| entry(peer, counts))
        .collect();
    my_story_first(&mut strip, || entry(me, Counts::default()));
    let hidden: Vec<_> = (sync.stories().list(true).into_iter())
        .map(|(peer, counts)| entry(peer, counts))
        .collect();
    StoriesView {
        strip,
        archived: archived_counts(&hidden),
        hidden,
        counts: sync.stories().counts(),
    }
}

pub(super) fn send(sync: &Sync, tx: &mpsc::UnboundedSender<Update>) {
    let _ = tx.send(Update::Stories(Arc::new(view(sync))));
}

fn load<F>(
    what: impl Fn() -> F + Send + 'static,
    tries: u32,
    commands: &mpsc::UnboundedSender<Command>,
) where
    F: std::future::Future<Output = tdr_data::Result<Loaded>> + Send,
{
    let commands = commands.clone();
    tokio::spawn(async move {
        for k in 1..=tries {
            match what().await {
                Ok(loaded) => {
                    let _ = commands.send(Command::StoriesLoaded(Arc::new(loaded)));
                    return;
                }
                Err(e) => debug!("stories: {e}"),
            }
            if k < tries {
                tokio::time::sleep(RETRY * k).await;
            }
        }
    });
}

const RETRY: Duration = Duration::from_secs(10);

/// Asks for all lists; the answer is [`Command::StoriesLoaded`].
fn load_all(sync: &Sync, commands: &mpsc::UnboundedSender<Command>) {
    let dialogs = sync.store().dialogs(0, ALL_DIALOGS).unwrap_or_default();
    let others = sync.story_candidates(dialogs.iter().map(|d| d.dialog.peer));
    let client = sync.client().clone();
    let what = move || {
        let (client, others) = (client.clone(), others.clone());
        async move { stories::load_all(&client, others).await }
    };
    load(what, 5, commands);
}

/// After every step of the data loop: what changed is shown, peers with a
/// first story are asked for theirs.
pub(super) fn step(
    sync: &mut Sync,
    commands: &mpsc::UnboundedSender<Command>,
    tx: &mpsc::UnboundedSender<Update>,
) {
    sync.expire_stories(sync.client().server_time());
    if sync.take_stories_stale() {
        load_all(sync, commands);
    }
    for peer in sync.take_stories_to_ask() {
        let client = sync.client().clone();
        let what = move || {
            let (client, peer) = (client.clone(), peer.clone());
            async move { stories::load_peer(&client, peer).await }
        };
        load(what, 1, commands);
    }
    if sync.take_stories_changed() {
        send(sync, tx);
    }
}

/// The demo's stories: some unseen, one live, ours to add, two archived.
pub(super) fn demo(dialogs: &[DialogItem], archived: &[DialogItem]) -> StoriesView {
    let counts = |total, unread, live| Counts {
        total,
        unread,
        live,
    };
    let of = [
        ("Alice", counts(3, 2, false)),
        ("Daniel", counts(1, 1, false)),
        ("Mom", counts(4, 0, false)),
        ("Telegram", counts(1, 0, false)),
        ("Boris", counts(1, 1, true)),
        ("Clara", counts(1, 0, false)),
        ("Elena", counts(2, 0, false)),
        ("Hanna", counts(1, 0, false)),
    ];
    let entry = |d: &DialogItem, counts| StoryEntry {
        peer: d.peer,
        name: d.name.split(' ').next().unwrap_or_default().into(),
        initials: d.initials.clone(),
        color: d.color,
        photo: None,
        counts,
        mine: false,
    };
    let mut strip: Vec<StoryEntry> = (of.into_iter())
        .filter_map(|(name, counts)| {
            let d = dialogs.iter().find(|d| d.name.starts_with(name))?;
            Some(entry(d, counts))
        })
        .collect();
    let hidden: Vec<StoryEntry> = (archived.iter().skip(1))
        .zip([counts(2, 1, false), counts(1, 0, false)])
        .map(|(d, counts)| entry(d, counts))
        .collect();
    let counts = (strip.iter().chain(&hidden))
        .map(|e| (e.peer, e.counts))
        .collect();
    my_story_first(&mut strip, || StoryEntry {
        peer: PeerKey::user(DEMO_ME),
        name: MY_STORY.into(),
        initials: "NF".into(),
        color: 4,
        photo: None,
        counts: Counts::default(),
        mine: true,
    });
    StoriesView {
        strip,
        archived: archived_counts(&hidden),
        hidden,
        counts,
    }
}

/// The demo account's user, not one of its chats.
const DEMO_ME: i64 = 77_000;

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: i64, mine: bool) -> StoryEntry {
        StoryEntry {
            peer: PeerKey::user(id),
            name: String::new(),
            initials: String::new(),
            color: 0,
            photo: None,
            counts: Counts::default(),
            mine,
        }
    }

    #[test]
    fn ours_stands_first() {
        let ids = |s: &[StoryEntry]| s.iter().map(|e| e.peer.id).collect::<Vec<_>>();
        let mut none = Vec::new();
        my_story_first(&mut none, || entry(1, true));
        assert!(none.is_empty());
        let mut others = vec![entry(2, false), entry(3, false)];
        my_story_first(&mut others, || entry(1, true));
        assert_eq!(ids(&others), [1, 2, 3]);
        let mut both = vec![entry(2, false), entry(1, true), entry(3, false)];
        my_story_first(&mut both, || unreachable!());
        assert_eq!(ids(&both), [1, 2, 3]);
    }
}
