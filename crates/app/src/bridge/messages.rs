//! Messages as the window draws them, made of cached rows.

use super::*;

/// tdesktop's `EmptyUserpic::InaccessibleName`: the initials of a deleted
/// account, drawn as its icon.
pub const INACCESSIBLE: &str = "\u{0}inaccessible";

/// What the message's own flags say about its menu's actions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MessagePerms {
    /// It can't be forwarded or copied (`noforwards`).
    pub noforwards: bool,
    /// We sent it (a channel's post too, which is never `out` here).
    pub mine: bool,
    /// Its text or caption can be changed (`Media::allowsEditCaption`; not a
    /// forward, not a bot's).
    pub editable: bool,
    /// A service message that takes no reactions (`HistoryItem::canReact`).
    pub no_reactions: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MessageItem {
    pub id: i32,
    pub out: bool,
    pub text: String,
    /// Shown instead of media that is not drawn yet ("Photo", "Voice message", ...).
    pub media: Option<String>,
    /// A service message: centered grey bubble with this text.
    pub service: Option<String>,
    /// Whose names are in it: a click shows them.
    pub service_names: Vec<(std::ops::Range<usize>, PeerKey)>,
    pub edited: bool,
    /// Outgoing messages: read by the other side (✓✓) or only sent (✓).
    pub read: Option<bool>,
    /// Ours not on the server yet (the clock, `Flag::Sending`).
    pub sending: bool,
    pub time: String,
    /// Unix time, for grouping and date dividers.
    pub date: i32,
    /// Sender name and color in groups (incoming messages only).
    pub sender: Option<(String, u8)>,
    pub author: Author,
    /// "Forwarded from" line: the original sender's name and userpic.
    pub forwarded: Option<ForwardLine>,
    /// The "go to original" button's target (`saved_from_peer`, `saved_from_msg_id`).
    pub original: Option<(PeerKey, i32)>,
    /// The caption goes above the media (`invert_media`).
    pub invert_media: bool,
    /// The views of a channel post's copy in its discussion group.
    pub views_text: Option<String>,
    /// "@bot" it was sent through (`HistoryMessageVia`).
    pub via: Option<String>,
    /// The badge by the sender's name in groups (`RightBadge`).
    pub badge: Option<Badge>,
    /// A voice or round video message not played yet (`isUnreadMedia`).
    pub media_unread: bool,
    /// The chat was added to a community: a card instead of the text.
    pub community: Option<Arc<community::CommunityCard>>,
    /// About a gift: its card under the text.
    pub gift: Option<Arc<gift_message::GiftCard>>,
    /// Other cards, and whom its media names.
    pub card: Option<Arc<card::MessageCard>>,
    /// A call (`HistoryView::Call`): drawn as its own media.
    pub call: Option<CallLine>,
    /// Pinned in its chat (the menu's "Pin" / "Unpin").
    pub pinned: bool,
    /// A bot's buttons: inline ones under it, a keyboard for the field.
    pub markup: Option<Arc<describe::Markup>>,
    /// Formatting and links of `text`, as byte ranges of it.
    pub entities: Vec<TextEntity>,
    /// When the original of a forward was sent, when it was edited (its menu
    /// shows the date).
    pub forward_date: Option<i32>,
    pub edit_date: Option<i32>,
    pub perms: MessagePerms,
    /// A channel post: its own bubble with the channel's name, no userpic.
    pub post: Option<Post>,
    pub reply: Option<ReplyLine>,
    /// The thread it belongs to (`reply_to_top_id`, or the replied message when
    /// that is the root): its reply to the root is not shown inside the thread.
    pub thread_root: Option<i32>,
    /// Its reactions under the text (`Reactions::InlineList`).
    pub reactions: Option<MessageReactions>,
    /// What its media is, drawn in the bubble (`HistoryView::Media`).
    pub media_view: Option<Arc<tdr_data::media::MediaView>>,
    /// Messages of one album share it (`groupedId`).
    pub grouped_id: Option<i64>,
}

impl MessageItem {
    /// A rich message (`tdr_data::rich::article`).
    pub fn is_article(&self) -> bool {
        (self.entities.iter()).any(|e| matches!(e.kind, TextKind::Block(_)))
    }
}

/// What a channel post shows besides its text (`Message` with `isPost`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Post {
    /// The view count before the time (`BottomInfo::_views`, short: "12.3K").
    pub views: Option<String>,
    /// The author's signature before the time ("Author, 12:30").
    pub signature: Option<String>,
    /// The comments button under the text: "3 comments", "Leave a comment".
    pub comments: Option<String>,
    /// The last commenters' userpics on it (`recent_repliers`).
    pub repliers: Vec<Author>,
    /// The discussion group its comments are in.
    pub discussion: Option<PeerKey>,
    /// The count under the round comments button beside media without a
    /// bubble (`repliesSmall`: empty without comments).
    pub comments_small: Option<String>,
}

/// The replied message over a message's text (`HistoryView::Reply`).
#[derive(Debug, Clone, PartialEq)]
pub struct ReplyLine {
    /// Where the replied message is (a click shows it there).
    pub peer: PeerKey,
    pub msg_id: i32,
    /// Its sender's name and color (`None`: no color, the service color).
    pub name: String,
    pub color: Option<u8>,
    /// Its first line, a media caption, "Loading..." or "Deleted message".
    pub text: String,
    /// How much of the text is not the message's own ("Photo", a file's name):
    /// in the link color.
    pub accent: usize,
    /// Byte ranges of the text drawn as custom emoji.
    pub custom: Vec<(std::ops::Range<usize>, i64)>,
    /// "Loading..." or "Deleted message" in place of it all (`_stateText`).
    pub missing: bool,
    /// The text is a quote of it (the quote icon).
    pub quote: bool,
    /// Its media's picture (`historyReplyPreview`), or the icon before a
    /// song's or a file's name.
    pub image: Option<PreviewImage>,
    pub type_icon: Option<TypeIcon>,
    /// A quote or a reply to another chat: the text on up to five lines
    /// (`HistoryMessageReply::_multiline`, `kNonExpandedLinesLimit`).
    pub multiline: bool,
    /// The other chat's kind before the name of an external reply
    /// (`Reply::PeerEmoji`).
    pub peer_icon: Option<ReplyPeerIcon>,
    /// A reply to someone in another group: its name after the sender's
    /// short name and the icon (`groupNameAdded`).
    pub group: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyPeerIcon {
    User,
    Group,
    Channel,
}

pub(super) fn reply_peer_icon(store: &Storage, key: PeerKey) -> ReplyPeerIcon {
    match key.kind {
        PeerKind::User => ReplyPeerIcon::User,
        PeerKind::Chat => ReplyPeerIcon::Group,
        PeerKind::Channel => {
            let group = store
                .peer(key)
                .ok()
                .flatten()
                .is_some_and(|p| describe::peer_info(&p).kind == ChatKind::Group);
            if group {
                ReplyPeerIcon::Group
            } else {
                ReplyPeerIcon::Channel
            }
        }
    }
}

/// The badge by a sender's name (`Message::refreshRightBadge`): a member's
/// tag in grey, an admin's or the owner's title on a tinted pill.
#[derive(Debug, Clone, PartialEq)]
pub struct Badge {
    pub text: String,
    pub role: BadgeRole,
    /// "channel" on a post's copy in its discussion group (not in its thread).
    pub channel: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeRole {
    User,
    Admin,
    Creator,
}

/// The admins of the supergroups opened (user, owner, title), for the badges.
pub(super) static GROUP_ADMINS: std::sync::LazyLock<std::sync::Mutex<HashMap<PeerKey, Admins>>> =
    std::sync::LazyLock::new(Default::default);

/// A group's admins: user id -> (the owner, their title).
pub(super) type Admins = HashMap<i64, (bool, Option<String>)>;

/// Loads a supergroup's admins once per run; true when they came now.
pub(super) async fn load_admins(sync: &mut Sync, peer: PeerKey) -> bool {
    if peer.kind != PeerKind::Channel || GROUP_ADMINS.lock().unwrap().contains_key(&peer) {
        return false;
    }
    let group = sync
        .store()
        .peer(peer)
        .ok()
        .flatten()
        .is_some_and(|p| describe::peer_info(&p).kind == ChatKind::Group);
    if !group {
        return false;
    }
    match sync.load_admins(peer).await {
        Ok(list) => {
            let map = list
                .into_iter()
                .map(|(id, creator, rank)| (id, (creator, rank)))
                .collect();
            GROUP_ADMINS.lock().unwrap().insert(peer, map);
            true
        }
        Err(e) => {
            error!("admins: {e}");
            false
        }
    }
}

/// A call in the history (`HistoryView::Call`).
#[derive(Debug, Clone, PartialEq)]
pub struct CallLine {
    pub title: String,
    /// The time, and the duration of a call that took place
    /// (`lng_call_duration_info`).
    pub status: String,
    pub missed: bool,
    pub video: bool,
}

pub(super) fn call_line(service: &describe::Service, out: bool, date: i32) -> Option<CallLine> {
    let time = present::message_time(date);
    // `MediaCall::Text` with `conference`: an invitation until it is answered.
    if let describe::Service::Conference {
        missed,
        active,
        duration,
    } = service
    {
        let took = duration.filter(|d| *d > 0);
        let missed = &(*missed && took.is_none());
        let title = match (out, missed) {
            (true, true) => "Declined group call",
            (false, true) => "Missed group call",
            (true, false) if took.is_some() => "Outgoing group call",
            (false, false) if took.is_some() => "Incoming group call",
            _ if *active => "Ongoing group call",
            _ => "Group call invitation",
        };
        return Some(CallLine {
            title: title.into(),
            status: match took {
                Some(d) => format!("{time}, {}", present::duration_words(d)),
                None => time,
            },
            missed: *missed,
            video: false,
        });
    }
    let describe::Service::Call {
        video,
        missed,
        duration,
    } = service
    else {
        return None;
    };
    Some(CallLine {
        title: present::call_title(*video, *missed, out).to_string(),
        status: match duration.filter(|d| *d > 0 && !*missed) {
            Some(d) => format!("{time}, {}", present::duration_words(d)),
            None => time,
        },
        missed: *missed,
        video: *video,
    })
}

/// The "Forwarded from" line (`HistoryMessageForwarded::text`).
#[derive(Debug, Clone, PartialEq)]
pub struct ForwardLine {
    /// A click on the name opens the channel at the post
    /// (`JumpToMessageClickHandler` for `IsForwardedFromChannel`).
    pub link: Option<(PeerKey, Option<i32>)>,
    pub name: String,
    /// The original sender (hidden senders have no userpic there).
    pub author: Option<Author>,
    /// It is a story.
    pub story: bool,
}

impl ForwardLine {
    /// Where a click on it goes: the post, else the sender.
    pub fn opens(&self) -> Option<(PeerKey, Option<i32>)> {
        self.link
            .or_else(|| Some((self.author.as_ref()?.key?, None)))
    }
}

/// Who wrote a message: for the userpic next to it and for grouping.
#[derive(Debug, Clone, PartialEq)]
pub struct Author {
    pub key: Option<PeerKey>,
    pub initials: String,
    pub color: u8,
    pub photo: Option<(i64, i32)>,
    /// A verification icon by an organization (`FromNameVerification`).
    pub verification: Option<i64>,
    /// After the name in a bubble (`_fromNameStatus`): a Premium user's star or
    /// emoji status, a channel's emoji status.
    pub badge: PeerBadge,
}

/// `HistoryItem::inReplyText` on one line: the text, or its media's name before
/// it ("Photo, caption"), and how many bytes are the name, drawn in the
/// service color (`WithCaptionNotificationText`).
pub fn in_reply_text(media: Option<&str>, text: &str) -> (String, usize) {
    let text = without_objects(text);
    let text = text.replace(['\n', '\r'], " ").trim().to_string();
    match media.filter(|m| !m.is_empty()) {
        None => (text, 0),
        Some(media) if text.is_empty() => (media.to_string(), media.len()),
        Some(media) => (format!("{media}, {text}"), media.len()),
    }
}

/// `Media::allowsEditCaption` (a text may have a link preview).
pub(super) fn editable_media(media: Option<&tdr_data::media::MediaView>) -> bool {
    use tdr_data::media::{DocKind, MediaView};
    match media {
        None | Some(MediaView::WebPage(_) | MediaView::Photo { .. }) => true,
        Some(MediaView::Document { doc, .. }) => {
            !matches!(doc.kind, DocKind::Sticker | DocKind::Round)
        }
        _ => false,
    }
}

pub(super) fn author_of(store: &Storage, key: PeerKey) -> Author {
    let row = store.peer(key).ok().flatten();
    let name = row.as_ref().map_or_else(String::new, |p| p.name.clone());
    let info = row.as_ref().map(describe::peer_info).unwrap_or_default();
    Author {
        key: Some(key),
        initials: initials_of(&name, &info),
        color: info.color.unwrap_or_else(|| color_index(key.id)),
        photo: info.photo,
        verification: info.bot_verification,
        badge: match info.emoji_status {
            Some(id) => PeerBadge::Status {
                id,
                verified: false,
            },
            None if info.premium => PeerBadge::Premium,
            None => PeerBadge::None,
        },
    }
}

pub(crate) fn message_items(
    store: &Storage,
    peer: PeerKey,
    messages: &[MessageRow],
) -> Vec<MessageItem> {
    let ctx = Context::load(store);
    let peer_kind = match peer.kind {
        PeerKind::Chat => ChatKind::Group,
        _ => store
            .peer(peer)
            .ok()
            .flatten()
            .map(|p| describe::peer_info(&p).kind)
            .unwrap_or_default(),
    };
    let is_group = peer_kind == ChatKind::Group;
    let is_channel = peer_kind == ChatKind::Channel;
    let is_saved = peer == PeerKey::user(ctx.self_id);
    let is_replies = peer == PeerKey::user(REPLIES_ID);
    let read_outbox = store
        .read_marks(peer)
        .ok()
        .flatten()
        .map_or(0, |(_, _, outbox)| outbox);
    let mut authors: std::collections::HashMap<PeerKey, Author> = Default::default();
    // Oldest first for display.
    messages
        .iter()
        .rev()
        .map(|m| {
            let (media, service, info) = marked_content(store, m, is_channel);
            let (service, service_names) = match service.map(|s| split_names(&s)) {
                Some((text, names)) => (Some(text), names),
                None => (None, Vec::new()),
            };
            let community = (info.service.as_ref())
                .and_then(|s| community::service(store, m, s, is_channel))
                .and_then(|(_, card)| card);
            let gift = (info.service.as_ref())
                .and_then(|s| gift_message::service(store, m, s))
                .and_then(|(_, card)| card);
            let of_media = tdr_data::media::of_message(&m.raw);
            let of_service = match &info.service {
                Some(describe::Service::StoryMention) => {
                    Some(service_message::story_mention(store, m).1)
                }
                Some(s) => service_message::card(store, m, s),
                None => None,
            };
            let card = (of_service.map(card::MessageCard::Parts))
                .or_else(|| card::of_media(store, of_media.as_ref()?));
            let story = match &of_media {
                Some(tdr_data::media::MediaView::Story {
                    peer,
                    id,
                    media,
                    gone,
                }) if info.service.is_none() => {
                    Some((*peer, story_media((*peer, *id), media.as_deref(), *gone)))
                }
                _ => None,
            };
            if gift.is_some() {
                let docs = tdr_data::gift_message::documents(m);
                docs.iter().for_each(know_document);
            }
            let fwd = info.forward.as_ref();
            let me = PeerKey::user(ctx.self_id);
            // `Message::hasOutLayout`: in Saved Messages everything is drawn as
            // outgoing except forwards from others; posts never are.
            let post = info.post && service.is_none();
            let out = if is_saved {
                fwd.is_none_or(|f| f.outgoing_in_saved(me))
            } else {
                m.out && !post
            };
            // `HistoryItem::displayFrom`: Saved Messages show forwards under their
            // original sender (or whom they were saved from).
            let saved_from = fwd.filter(|_| (is_saved && !out) || is_replies).map(|f| {
                if f.forward_of_forward && !is_replies {
                    (f.saved_from, f.saved_from_name.clone())
                } else {
                    (f.from, f.from_name.clone())
                }
            });
            let (author, sender) = match &saved_from {
                Some((Some(key), _)) => {
                    let author = authors
                        .entry(*key)
                        .or_insert_with(|| author_of(store, *key))
                        .clone();
                    let name = peer_name(store, *key);
                    let color = author.color;
                    (author, Some((name, color)))
                }
                Some((None, name)) => {
                    let name = name.clone().unwrap_or_default();
                    let author = hidden_author(&name);
                    let color = author.color;
                    (author, Some((name, color)))
                }
                // `hasFromName` without `hasFromPhoto`: the channel's name on every
                // post (posts are never attached), its color.
                None if post => {
                    let author = authors
                        .entry(peer)
                        .or_insert_with(|| author_of(store, peer))
                        .clone();
                    let color = author.color;
                    (author, Some((peer_name(store, peer), color)))
                }
                None => {
                    // Sent as the group or a channel (`SendAsPeers`): ours, under
                    // that name (`displayFrom` is not us).
                    let sent_as = (m.out && is_group)
                        .then(|| m.from.unwrap_or(peer))
                        .filter(|k| *k != me);
                    let key = match sent_as {
                        Some(k) => k,
                        None if m.out => me,
                        None => m.from.unwrap_or(peer),
                    };
                    let author = authors
                        .entry(key)
                        .or_insert_with(|| author_of(store, key))
                        .clone();
                    let sender = if let Some(k) = sent_as {
                        Some((peer_name(store, k), author.color))
                    } else {
                        (is_group && !m.out)
                            .then(|| m.from.map(|from| (peer_name(store, from), author.color)))
                            .flatten()
                    };
                    (author, sender)
                }
            };
            // `displayForwardedFrom`: in Saved Messages only when it was saved from
            // someone else than its original sender; never on a channel's post
            // copied to its discussion group (`discussionPostOriginalSender`).
            let discussion_post = is_group
                && fwd.is_some_and(|f| {
                    f.from
                        .is_some_and(|k| k.kind == tdr_data::tdr_storage::PeerKind::Channel)
                        && f.original.is_some_and(|(k, _)| Some(k) == f.from)
                });
            let forwarded = fwd
                .filter(|_| !discussion_post && !is_replies)
                .filter(|f| {
                    !is_saved
                        || (f.forward_of_forward
                            && (f.saved_from_name.is_some() || f.saved_from != f.from))
                })
                .map(|f| {
                    let name = f
                        .from
                        .map(|k| peer_name(store, k))
                        .or_else(|| f.from_name.clone())
                        .unwrap_or_default();
                    ForwardLine {
                        link: f
                            .from
                            .filter(|k| k.kind == PeerKind::Channel)
                            .map(|k| (k, f.channel_post)),
                        // `lng_forwarded_signed`: "Channel (Author)".
                        name: match &f.post_author {
                            Some(a) => format!("{name} ({a})"),
                            None => name,
                        },
                        author: f.from.map(|k| {
                            authors
                                .entry(k)
                                .or_insert_with(|| author_of(store, k))
                                .clone()
                        }),
                        story: false,
                    }
                });
            // Calls are bubbles with their own media, not service lines.
            let call_item = info
                .service
                .as_ref()
                .and_then(|s| call_line(s, out, m.date));
            let call = call_item.is_some();
            let article = (info.rich_text.as_ref())
                .and_then(|_| tdr_data::rich::article_of(&m.raw))
                .filter(|flat| !flat.text.is_empty());
            let is_article = article.is_some();
            let (text, entities) = if call {
                (String::new(), Vec::new())
            } else if let Some(flat) = article {
                message_text(&flat.text, &flat.entities)
            } else if matches!(story, Some((_, StoryMedia::Gone))) {
                ("This story has expired.".into(), Vec::new())
            } else {
                message_text(&row_text(m, &info), &info.entities)
            };
            MessageItem {
                id: m.id,
                out,
                date: m.date,
                text,
                entities,
                forward_date: info.forward.as_ref().map(|f| f.date),
                edit_date: info.edit_date,
                perms: MessagePerms {
                    noforwards: info.noforwards,
                    mine: m.out,
                    editable: info.forward.is_none()
                        && info.via_bot.is_none()
                        && info.rich_text.is_none()
                        && info.service.is_none()
                        && editable_media(tdr_data::media::of_message(&m.raw).as_ref()),
                    no_reactions: info.service.is_some() && !info.reactions_possible,
                },
                post: post.then(|| Post {
                    views: info.views.map(present::count_short),
                    signature: info.post_author.clone(),
                    comments: info.comments.map(present::comments_text),
                    repliers: info
                        .recent_repliers
                        .iter()
                        .take(3)
                        .map(|&k| {
                            authors
                                .entry(k)
                                .or_insert_with(|| author_of(store, k))
                                .clone()
                        })
                        .collect(),
                    discussion: info.comments_channel.map(PeerKey::channel),
                    comments_small: info.comments.filter(|&n| n > 0).map(present::count_short),
                }),
                reply: info
                    .reply
                    .as_ref()
                    .and_then(|r| reply_line(store, peer, r, &ctx)),
                thread_root: info.reply.as_ref().and_then(|r| r.top_id.or(r.msg_id)),
                reactions: reaction_buttons(
                    info.reactions.as_ref(),
                    (peer.kind == PeerKind::User && !is_saved).then_some(peer),
                    PeerKey::user(ctx.self_id),
                    &mut |k| {
                        authors
                            .entry(k)
                            .or_insert_with(|| author_of(store, k))
                            .clone()
                    },
                ),
                media: media.filter(|_| !is_article),
                // An article has its pictures in its text.
                media_view: match story.as_ref() {
                    Some((_, StoryMedia::Known(media))) => Some((**media).clone()),
                    Some(_) => None,
                    None => of_media,
                }
                .filter(|_| !is_article)
                .map(|v| {
                    let v = polls::seen(v, &m.raw, (peer, m.id), ctx.self_id);
                    // Stickers (and a set link's) are downloaded like custom
                    // emoji.
                    let know = |raw: &tdr_data::tdr_tl::enums::Document| {
                        know_document(raw);
                        if let tdr_data::tdr_tl::enums::Document::Document(d) = raw {
                            KNOWN_ORIGINS.lock().unwrap().insert(d.id, (peer, m.id));
                        }
                    };
                    match &v {
                        tdr_data::media::MediaView::Document { doc, .. } => {
                            if let Some(raw) = &doc.raw {
                                know(raw);
                            }
                        }
                        tdr_data::media::MediaView::WebPage(w) => {
                            for raw in w.set_stickers.iter().chain(&w.gift_docs) {
                                know(raw);
                            }
                        }
                        _ => {}
                    }
                    Arc::new(v)
                }),
                grouped_id: info.grouped_id,
                service_names,
                service: service.filter(|_| !call),
                edited: info.edited,
                // Saved Messages are never unread: their outgoing ones show ✓✓.
                sending: false,
                read: if is_saved {
                    out.then_some(true)
                } else {
                    (m.out && !is_channel).then_some(m.id <= read_outbox)
                },
                time: match fwd {
                    // `FillDates`: a forward tells when it was sent there.
                    Some(f) if f.original.is_some() && f.saved_date.is_some() => {
                        present::date_and_time(f.saved_date.unwrap_or(f.date))
                    }
                    Some(f) if is_saved && f.date > 0 => present::date_and_time(f.date),
                    _ => present::message_time(m.date),
                },
                sender,
                author,
                forwarded: match &story {
                    Some((of, _)) => {
                        let author = author_of(store, *of);
                        Some(ForwardLine {
                            link: None,
                            name: peer_name(store, *of),
                            author: Some(author),
                            story: true,
                        })
                    }
                    None => forwarded,
                },
                original: fwd.and_then(|f| f.original),
                invert_media: info.invert_media,
                media_unread: info.media_unread,
                community,
                gift,
                card: card.map(Arc::new),
                call: call_item,
                pinned: info.pinned,
                markup: info.markup.clone().map(Arc::new),
                // Forwards of channel posts carry their views too.
                views_text: info.views.filter(|_| !post).map(present::count_short),
                via: info.via_bot.and_then(|id| {
                    store
                        .peer(PeerKey::user(id))
                        .ok()
                        .flatten()
                        .and_then(|row| describe::username(&row))
                        .map(|name| format!("@{name}"))
                }),
                badge: if out || post {
                    None
                } else if discussion_post {
                    Some(Badge {
                        text: "channel".into(),
                        role: BadgeRole::User,
                        channel: true,
                    })
                } else if is_group {
                    let admins = GROUP_ADMINS.lock().unwrap();
                    let admin = m
                        .from
                        .filter(|k| k.kind == PeerKind::User)
                        .and_then(|k| admins.get(&peer)?.get(&k.id).cloned());
                    match admin {
                        Some((creator, rank)) => Some(Badge {
                            text: rank.filter(|r| !r.is_empty()).unwrap_or_else(|| {
                                if creator { "owner" } else { "admin" }.to_string()
                            }),
                            role: if creator {
                                BadgeRole::Creator
                            } else {
                                BadgeRole::Admin
                            },
                            channel: false,
                        }),
                        // An anonymous admin signs with their title.
                        None if m.from == Some(peer) => {
                            info.post_author.clone().map(|text| Badge {
                                text,
                                role: BadgeRole::User,
                                channel: false,
                            })
                        }
                        None => info
                            .from_rank
                            .clone()
                            .filter(|r| !r.is_empty())
                            .map(|text| Badge {
                                text,
                                role: BadgeRole::User,
                                channel: false,
                            }),
                    }
                } else {
                    None
                },
            }
        })
        .collect()
}

/// The id a hidden sender's color comes from (`Data::FakePeerIdForJustName`): the
/// name's CRC-32 in UTF-16.
pub(super) fn fake_id(name: &str) -> i64 {
    let crc = !(name.encode_utf16().flat_map(u16::to_le_bytes)).fold(!0u32, |crc, b| {
        (0..8).fold(crc ^ u32::from(b), |crc, _| {
            (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg())
        })
    });
    let base = if name.is_empty() {
        777
    } else {
        (crc as i32).unsigned_abs()
    };
    (0xFE << 32) + i64::from(base)
}

/// A hidden sender ("Forwarded from" a name only): initials and a color from the
/// name.
pub(super) fn hidden_author(name: &str) -> Author {
    Author {
        key: None,
        initials: initials(name),
        color: color_index(fake_id(name)),
        photo: None,
        verification: None,
        badge: PeerBadge::None,
    }
}

/// A post's link (`exportDirectMessageLink`): private channels by their id.
pub(super) fn post_link(peer: PeerKey, id: i32, username: Option<String>) -> String {
    match username {
        Some(name) => format!("https://t.me/{name}/{id}"),
        None => format!("https://t.me/c/{}/{id}", peer.id),
    }
}
