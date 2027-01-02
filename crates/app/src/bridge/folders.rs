//! Folders of chats: their counters and which chats are in them.

use super::*;

/// A folder in the column on the left (`Window::FiltersMenu`).
#[derive(Debug, Clone, PartialEq)]
pub struct FolderItem {
    /// 0: "All chats".
    pub id: i32,
    pub title: String,
    pub icon: FilterIcon,
    /// Unread chats, and whether all of them are muted (a grey badge).
    pub badge: Option<(u32, bool)>,
}

/// The folders and the one the chat list shows.
pub(super) struct Folders {
    pub(super) entries: Vec<FilterEntry>,
    pub(super) active: i32,
    /// What the column was last sent (sent again only when it changes).
    pub(super) sent: Option<Vec<FolderItem>>,
    /// The counters last sent.
    pub(super) state_sent: Option<AccountState>,
    /// The archive is open (its list is sent too), with this many chats shown.
    pub(super) archive_open: bool,
    pub(super) archive_shown: usize,
    /// The archive row last sent.
    pub(super) archive_sent: Option<Option<ArchiveInfo>>,
    /// The communities the window shows.
    pub(super) communities: Vec<PeerKey>,
    /// The profiles it shows.
    pub(super) profiles: Vec<profile::ProfileKey>,
}

impl Folders {
    pub(super) fn new(entries: Vec<FilterEntry>) -> Self {
        Self {
            entries,
            active: 0,
            sent: None,
            state_sent: None,
            archive_open: false,
            archive_shown: DIALOGS,
            archive_sent: None,
            communities: Vec::new(),
            profiles: Vec::new(),
        }
    }

    pub(super) fn any(&self) -> bool {
        self.entries
            .iter()
            .any(|e| matches!(e, FilterEntry::Folder(_)))
    }

    pub(super) fn filter(&self, id: i32) -> Option<&ChatFilter> {
        self.entries.iter().find_map(|e| match e {
            FilterEntry::Folder(f) if f.id == id => Some(f),
            _ => None,
        })
    }

    pub(super) fn set(&mut self, entries: Vec<FilterEntry>) {
        self.entries = entries;
        if self.filter(self.active).is_none() {
            self.active = 0;
        }
    }
}

/// What a folder needs to know about a cached chat.
pub(super) fn chat_traits(store: &Storage, d: &DialogView, ctx: &Context) -> ChatTraits {
    let info = d.peer.as_ref().map(describe::peer_info).unwrap_or_default();
    let kind = match d.dialog.peer.kind {
        PeerKind::Chat => ChatKind::Group,
        _ => info.kind,
    };
    let muted = muted(store, d, &info, kind, ctx);
    let (unread, unread_muted) = if info.forum {
        let topics = forum_unread(store, ctx, d.dialog.peer, d.dialog.unread_count, muted);
        (topics.topics > 0, topics.unmuted == 0)
    } else {
        (d.dialog.unread_count > 0, muted)
    };
    ChatTraits {
        peer: d.dialog.peer,
        kind,
        contact: info.contact,
        muted,
        unread: unread || d.dialog.unread_mark,
        unread_muted,
        mention: d.dialog.unread_mentions > 0,
        archived: d.dialog.folder_id == 1,
    }
}
