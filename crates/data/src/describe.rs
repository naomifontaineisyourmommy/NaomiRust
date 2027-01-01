//! What the UI needs to know about cached messages and peers beyond their text and
//! name: media kind, service action, "edited", peer kind, color, members, status,
//! userpic. Read from the TL objects kept in the cache rows (`raw`), so nothing has to
//! be stored twice. The UI turns these into strings (tdesktop's `lng_in_dlg_*`,
//! `lng_action_*`).

use tdr_storage::{MessageRow, PeerKey, PeerRow};
use tdr_tl::{Deserializable, enums};

/// A message's media, as the chat list names it (`HistoryItem::notificationText`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Media {
    Photo,
    Video,
    Gif,
    VoiceMessage,
    VideoMessage,
    /// Music: performer and title (or the file name).
    Audio(String),
    /// The sticker's emoji.
    Sticker(String),
    /// The file name.
    File(String),
    Contact,
    Location,
    LiveLocation,
    /// The venue title.
    Venue(String),
    /// The question.
    Poll(String),
    /// The emoji (🎲, 🎯, ...).
    Dice(String),
    Game(String),
    Invoice(String),
    Story,
    Giveaway {
        one: bool,
        results: bool,
    },
    /// Photos and videos for Stars.
    Paid,
    Checklist,
    /// Anything else (unsupported here).
    Other,
}

/// A service message (`messageService`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Service {
    ChatCreate {
        title: String,
    },
    /// A channel or supergroup made (`messageActionChannelCreate`).
    ChannelCreate {
        title: String,
    },
    EditTitle {
        title: String,
    },
    EditPhoto,
    DeletePhoto,
    AddUsers {
        users: Vec<i64>,
    },
    DeleteUser {
        user: i64,
    },
    JoinedByLink,
    JoinedByRequest,
    /// Of any kind (`crate::gift_message`).
    Gift(Box<crate::gift_message::GiftMessage>),
    /// `messageActionChangeCommunity`: added to a community, or (`None`)
    /// removed from it.
    ChangeCommunity {
        community: Option<i64>,
    },
    JoinedViaCommunity {
        community: i64,
    },
    Migrated,
    PinMessage,
    HistoryClear,
    Call {
        video: bool,
        missed: bool,
        duration: Option<i32>,
    },
    /// `messageActionConferenceCall`.
    Conference {
        missed: bool,
        active: bool,
        duration: Option<i32>,
    },
    GroupCall {
        ended: bool,
        /// How long it went (`duration`), when it ended.
        duration: Option<i32>,
    },
    /// `messageActionInviteToGroupCall`.
    InviteToGroupCall {
        users: Vec<i64>,
    },
    /// `messageActionSetMessagesTTL`: seconds, 0 when switched off.
    SetTtl {
        period: i32,
    },
    TopicCreate {
        title: String,
    },
    /// `messageActionTopicEdit`: what changed.
    TopicEdit {
        title: Option<String>,
        icon_changed: bool,
        closed: Option<bool>,
        hidden: Option<bool>,
    },
    /// A bot's own text (`messageActionCustomAction`).
    Custom {
        text: String,
    },
    BotAllowed {
        domain: Option<String>,
    },
    GameScore {
        score: i32,
    },
    BoostApply {
        boosts: i32,
    },
    ScreenshotTaken,
    ContactSignUp,
    /// `HasStoryMention`: a story with a mention of us, or of the other side.
    StoryMention,
    /// Payments, giveaways, themes and the like.
    Action(Box<crate::service_action::Action>),
    Other,
}

/// What a bot's button does (`HistoryMessageMarkupButton::Type`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BotAction {
    /// Sends its text (`Default`).
    Text,
    Url(String),
    /// `getBotCallbackAnswer` with this data.
    Callback(Vec<u8>),
    SwitchInline {
        query: String,
        same_peer: bool,
    },
    Copy(String),
    UserProfile(i64),
    /// Login to a site (`urlAuth`): its URL is opened here.
    UrlAuth(String),
    WebView(String),
    Game,
    Buy,
    RequestPhone,
    RequestLocation,
    RequestPoll,
    RequestPeer,
    Disabled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotButton {
    pub text: String,
    pub action: BotAction,
    /// Its background (`HistoryMessageMarkupButton::Color`).
    pub color: ButtonColor,
    /// A custom emoji before the text (`Visual::iconId`).
    pub icon: Option<i64>,
}

/// A button's background (`keyboardButtonStyle`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ButtonColor {
    #[default]
    Normal,
    Primary,
    Danger,
    Success,
}

/// `ParseVisual`: danger wins over primary over success.
fn button_visual(style: Option<&enums::KeyboardButtonStyle>) -> (ButtonColor, Option<i64>) {
    let Some(enums::KeyboardButtonStyle::KeyboardButtonStyle(s)) = style else {
        return (ButtonColor::Normal, None);
    };
    let color = if s.bg_danger {
        ButtonColor::Danger
    } else if s.bg_primary {
        ButtonColor::Primary
    } else if s.bg_success {
        ButtonColor::Success
    } else {
        ButtonColor::Normal
    };
    (color, s.icon.filter(|&id| id != 0))
}

/// A message's buttons (`HistoryMessageReplyMarkup`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Markup {
    /// Under the message (`replyInlineMarkup`).
    Inline(Vec<Vec<BotButton>>),
    /// Instead of the field's emoji panel (`replyKeyboardMarkup`).
    Keyboard {
        rows: Vec<Vec<BotButton>>,
        resize: bool,
        single_use: bool,
        placeholder: Option<String>,
    },
    Hide,
    ForceReply {
        placeholder: Option<String>,
    },
}

/// What an inline button (under a message or in an article) does.
pub(crate) fn inline_action(kind: &enums::InlineButtonType) -> BotAction {
    use enums::InlineButtonType as T;
    match kind {
        T::Url(u) => BotAction::Url(u.url.clone()),
        T::UrlAuth(u) => BotAction::UrlAuth(u.url.clone()),
        T::InputInlineButtonTypeUrlAuth(u) => BotAction::UrlAuth(u.url.clone()),
        T::WebView(w) => BotAction::WebView(w.url.clone()),
        T::Callback(c) => BotAction::Callback(c.data.to_vec()),
        T::Game => BotAction::Game,
        T::Buy => BotAction::Buy,
        T::SwitchInline(s) => BotAction::SwitchInline {
            query: s.query.clone(),
            same_peer: s.same_peer,
        },
        T::UserProfile(u) => BotAction::UserProfile(u.user_id),
        T::InputInlineButtonTypeUserProfile(_) => BotAction::Disabled,
        T::Copy(c) => BotAction::Copy(c.copy_text.clone()),
        T::Disabled => BotAction::Disabled,
    }
}

fn markup(m: &enums::ReplyMarkup) -> Markup {
    use enums::ReplyMarkup as R;
    match m {
        R::ReplyKeyboardHide(_) => Markup::Hide,
        R::ReplyKeyboardForceReply(f) => Markup::ForceReply {
            placeholder: f.placeholder.clone(),
        },
        R::ReplyKeyboardMarkup(k) => Markup::Keyboard {
            rows: k
                .rows
                .iter()
                .map(|r| {
                    let enums::KeyboardButtonRow::KeyboardButtonRow(r) = r;
                    r.buttons
                        .iter()
                        .map(|b| {
                            let enums::KeyboardButton::KeyboardButton(b) = b;
                            use enums::ButtonType as T;
                            let (color, icon) = button_visual(b.style.as_ref());
                            BotButton {
                                text: b.text.clone(),
                                color,
                                icon,
                                action: match &b.r#type {
                                    T::Default => BotAction::Text,
                                    T::RequestPhone => BotAction::RequestPhone,
                                    T::RequestGeoLocation => BotAction::RequestLocation,
                                    T::RequestPoll(_) => BotAction::RequestPoll,
                                    T::RequestPeer(_) | T::InputButtonTypeRequestPeer(_) => {
                                        BotAction::RequestPeer
                                    }
                                    T::SimpleWebView(w) => BotAction::WebView(w.url.clone()),
                                },
                            }
                        })
                        .collect()
                })
                .collect(),
            resize: k.resize,
            single_use: k.single_use,
            placeholder: k.placeholder.clone(),
        },
        R::ReplyInlineMarkup(i) => Markup::Inline(
            i.rows
                .iter()
                .map(|r| {
                    let enums::KeyboardInlineButtonRow::KeyboardInlineButtonRow(r) = r;
                    r.buttons
                        .iter()
                        .map(|b| {
                            let enums::KeyboardInlineButton::KeyboardInlineButton(b) = b;
                            let (color, icon) = button_visual(b.style.as_ref());
                            BotButton {
                                text: b.text.clone(),
                                color,
                                icon,
                                action: inline_action(&b.r#type),
                            }
                        })
                        .collect()
                })
                .collect(),
        ),
    }
}

/// What a message replies to (`messageReplyHeader`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplyTo {
    pub msg_id: Option<i32>,
    /// The chat of the replied message when it is another one.
    pub peer: Option<PeerKey>,
    /// The thread's root (a topic, a post's comments).
    pub top_id: Option<i32>,
    pub forum_topic: bool,
    /// The quoted part (`quote_text`).
    pub quote: Option<String>,
    /// A reply to a message of a chat we can't see (`reply_from`): its sender.
    pub from: Option<PeerKey>,
    pub from_name: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MessageInfo {
    pub media: Option<Media>,
    pub service: Option<Service>,
    /// Shown as "edited" next to the time (`edit_date` without `edit_hide`).
    pub edited: bool,
    /// When it was last edited (shown in its context menu).
    pub edit_date: Option<i32>,
    /// Messages of one album share it.
    pub grouped_id: Option<i64>,
    /// A channel post (views, signature).
    pub post: bool,
    /// How many saw the post (`views`).
    pub views: Option<i32>,
    /// The author's signature of a post (`post_author`).
    pub post_author: Option<String>,
    /// A post with a discussion group: its comment count (`replies` with
    /// `comments`).
    pub comments: Option<i32>,
    /// The last commenters (`recent_repliers`), for the comments button.
    pub recent_repliers: Vec<PeerKey>,
    /// The discussion group of a post's comments (`replies.channel_id`).
    pub comments_channel: Option<i64>,
    pub reply: Option<ReplyTo>,
    pub forward: Option<Forward>,
    /// Formatting and links of the text (`message.entities`).
    pub entities: Vec<Entity>,
    /// Its reactions (`message.reactions`).
    pub reactions: Option<Reactions>,
    /// It takes them (a service message only with `reactions_are_possible`).
    pub reactions_possible: bool,
    /// The caption goes above the media (`invert_media`).
    pub invert_media: bool,
    /// Pinned in its chat (`pinned`).
    pub pinned: bool,
    /// A bot's buttons (`reply_markup`).
    pub markup: Option<Markup>,
    /// A voice or round video message not played yet (`media_unread`).
    pub media_unread: bool,
    /// It can't be forwarded or saved (`noforwards`).
    pub noforwards: bool,
    /// The sender's tag in the group (`from_rank`).
    pub from_rank: Option<String>,
    /// Sent through an inline bot (`via_bot_id`).
    pub via_bot: Option<i64>,
    /// A rich message's text (`rich_message`, flattened by `rich`; its
    /// entities are `entities`), instead of the empty `message`.
    pub rich_text: Option<String>,
}

/// A reaction (`Data::ReactionId`): an emoji, a custom emoji or the paid star.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ReactionKey {
    Emoji(String),
    Custom(i64),
    Paid,
}

impl ReactionKey {
    pub fn of(reaction: &enums::Reaction) -> Option<ReactionKey> {
        match reaction {
            enums::Reaction::Emoji(e) => Some(ReactionKey::Emoji(e.emoticon.clone())),
            enums::Reaction::CustomEmoji(c) => Some(ReactionKey::Custom(c.document_id)),
            enums::Reaction::Paid => Some(ReactionKey::Paid),
            enums::Reaction::Empty => None,
        }
    }

    pub fn tl(&self) -> enums::Reaction {
        match self {
            ReactionKey::Emoji(e) => tdr_tl::types::ReactionEmoji {
                emoticon: e.clone(),
            }
            .into(),
            ReactionKey::Custom(id) => {
                tdr_tl::types::ReactionCustomEmoji { document_id: *id }.into()
            }
            ReactionKey::Paid => enums::Reaction::Paid,
        }
    }
}

/// One reaction of a message and how many chose it (`MessageReaction`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionCount {
    pub key: ReactionKey,
    pub count: i32,
    /// Ours: the order we chose it in (`my`).
    pub chosen_order: Option<i32>,
}

/// A message's reactions (`messageReactions`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Reactions {
    pub list: Vec<ReactionCount>,
    /// Who reacted lately, with what (`recent_reactions`; `my`: we did).
    pub recent: Vec<(PeerKey, ReactionKey, bool)>,
    /// Saved Messages tags (`reactions_as_tags`).
    pub tags: bool,
    pub can_see_list: bool,
    /// A recent reaction we have not seen (`MessageReactions::hasUnread`).
    pub unread: bool,
}

/// `Data::Reactions::HasUnread`: a recent reaction is marked unread.
pub fn reactions_unread(r: &enums::MessageReactions) -> bool {
    let enums::MessageReactions::MessageReactions(r) = r;
    r.recent_reactions.iter().flatten().any(|p| {
        let enums::MessagePeerReaction::MessagePeerReaction(p) = p;
        p.unread
    })
}

/// `MessageReactions::markRead`: no recent reaction is unread any more.
pub fn mark_reactions_read(r: &mut enums::MessageReactions) -> bool {
    let enums::MessageReactions::MessageReactions(r) = r;
    let mut changed = false;
    for p in r.recent_reactions.iter_mut().flatten() {
        let enums::MessagePeerReaction::MessagePeerReaction(p) = p;
        changed |= std::mem::take(&mut p.unread);
    }
    changed
}

/// `HistoryItem::updateReactions`: the reactions of `reactions`; a `min` list
/// (without ours) keeps which ones we chose from `old`.
pub fn reactions(
    reactions: &enums::MessageReactions,
    old: Option<&enums::MessageReactions>,
) -> enums::MessageReactions {
    let enums::MessageReactions::MessageReactions(new) = reactions;
    if !new.min {
        return reactions.clone();
    }
    let Some(enums::MessageReactions::MessageReactions(old)) = old else {
        return reactions.clone();
    };
    let mut merged = (**new).clone();
    for r in &mut merged.results {
        let enums::ReactionCount::ReactionCount(r) = r;
        r.chosen_order = old.results.iter().find_map(|o| {
            let enums::ReactionCount::ReactionCount(o) = o;
            (o.reaction == r.reaction)
                .then_some(o.chosen_order)
                .flatten()
        });
    }
    merged.into()
}

fn reactions_of(r: &enums::MessageReactions) -> Option<Reactions> {
    let enums::MessageReactions::MessageReactions(r) = r;
    let list: Vec<ReactionCount> = r
        .results
        .iter()
        .filter_map(|c| {
            let enums::ReactionCount::ReactionCount(c) = c;
            Some(ReactionCount {
                key: ReactionKey::of(&c.reaction)?,
                count: c.count,
                chosen_order: c.chosen_order,
            })
        })
        .filter(|c| c.count > 0)
        .collect();
    if list.is_empty() {
        return None;
    }
    Some(Reactions {
        list,
        recent: r
            .recent_reactions
            .iter()
            .flatten()
            .filter_map(|p| {
                let enums::MessagePeerReaction::MessagePeerReaction(p) = p;
                Some((
                    crate::convert::peer_key(&p.peer_id),
                    ReactionKey::of(&p.reaction)?,
                    p.my,
                ))
            })
            .collect(),
        tags: r.reactions_as_tags,
        can_see_list: r.can_see_list,
        unread: r.recent_reactions.iter().flatten().any(|p| {
            let enums::MessagePeerReaction::MessagePeerReaction(p) = p;
            p.unread
        }),
    })
}

/// A formatting or link entity of a message text (`MessageEntity`). Offsets are in
/// UTF-16 code units, as the API sends them; [`Entity::byte_range`] converts them.
#[derive(Debug, Clone, PartialEq)]
pub struct Entity {
    pub offset: i32,
    pub length: i32,
    pub kind: EntityKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EntityKind {
    Bold,
    Italic,
    Underline,
    Strike,
    Spoiler,
    /// Inline code: copied on click.
    Code,
    /// A code block with its language (empty: none).
    Pre {
        language: String,
    },
    Blockquote {
        collapsed: bool,
    },
    /// The text is the link.
    Url,
    /// A link hidden behind other text.
    TextUrl(String),
    Email,
    /// `@username`.
    Mention,
    /// A mention of a user without a username.
    MentionName(i64),
    Hashtag,
    Cashtag,
    BotCommand,
    Phone,
    BankCard,
    /// A custom emoji in place of the text (its fallback emoji).
    CustomEmoji(i64),
    /// A block of an article (`rich::article`).
    Block(crate::rich::Block),
    /// A block of an article that holds others.
    Frame(crate::rich::Frame),
    /// Highlighted text of an article (`textMarked`).
    Marked,
    /// A formula in a line of an article: its TeX, over one
    /// [`crate::rich::OBJECT`].
    Math(String),
    /// A button inside of an article's text; `link`: looks like a link.
    Button {
        button: Box<BotButton>,
        link: bool,
    },
    /// A date (`messageEntityFormattedDate`): with no flags the text stays and is a
    /// link; with flags the client shows the date in that format instead.
    FormattedDate {
        date: i32,
        flags: DateFlags,
    },
}

/// How a formatted date is shown (`FormattedDateFlag`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DateFlags {
    pub relative: bool,
    pub short_time: bool,
    pub long_time: bool,
    pub short_date: bool,
    pub long_date: bool,
    pub day_of_week: bool,
}

impl DateFlags {
    pub fn any(self) -> bool {
        self != Self::default()
    }
}

impl Entity {
    /// The entity's byte range in `text`, or `None` when it falls outside it.
    pub fn byte_range(&self, text: &str) -> Option<std::ops::Range<usize>> {
        let start = utf16_to_byte(text, self.offset.max(0) as usize)?;
        let end = utf16_to_byte(text, (self.offset.max(0) + self.length.max(0)) as usize)?;
        (start < end).then_some(start..end)
    }
}

/// The byte offset of UTF-16 offset `units` (rounded up to a char boundary), `None`
/// past the end.
fn utf16_to_byte(text: &str, units: usize) -> Option<usize> {
    let mut counted = 0;
    for (i, ch) in text.char_indices() {
        if counted >= units {
            return Some(i);
        }
        counted += ch.len_utf16();
    }
    (counted >= units).then_some(text.len())
}

pub(crate) fn entities(list: &[enums::MessageEntity]) -> Vec<Entity> {
    use enums::MessageEntity as E;
    list.iter()
        .filter_map(|e| {
            let (offset, length, kind) = match e {
                E::Bold(e) => (e.offset, e.length, EntityKind::Bold),
                E::Italic(e) => (e.offset, e.length, EntityKind::Italic),
                E::Underline(e) => (e.offset, e.length, EntityKind::Underline),
                E::Strike(e) => (e.offset, e.length, EntityKind::Strike),
                E::Spoiler(e) => (e.offset, e.length, EntityKind::Spoiler),
                E::Code(e) => (e.offset, e.length, EntityKind::Code),
                E::Pre(e) => (
                    e.offset,
                    e.length,
                    EntityKind::Pre {
                        language: e.language.clone(),
                    },
                ),
                E::Blockquote(e) => (
                    e.offset,
                    e.length,
                    EntityKind::Blockquote {
                        collapsed: e.collapsed,
                    },
                ),
                E::Url(e) => (e.offset, e.length, EntityKind::Url),
                E::TextUrl(e) => (e.offset, e.length, EntityKind::TextUrl(e.url.clone())),
                E::Email(e) => (e.offset, e.length, EntityKind::Email),
                E::Mention(e) => (e.offset, e.length, EntityKind::Mention),
                E::MentionName(e) => (e.offset, e.length, EntityKind::MentionName(e.user_id)),
                E::Hashtag(e) => (e.offset, e.length, EntityKind::Hashtag),
                E::Cashtag(e) => (e.offset, e.length, EntityKind::Cashtag),
                E::CustomEmoji(e) => (e.offset, e.length, EntityKind::CustomEmoji(e.document_id)),
                E::BotCommand(e) => (e.offset, e.length, EntityKind::BotCommand),
                E::Phone(e) => (e.offset, e.length, EntityKind::Phone),
                E::BankCard(e) => (e.offset, e.length, EntityKind::BankCard),
                E::FormattedDate(e) => (
                    e.offset,
                    e.length,
                    EntityKind::FormattedDate {
                        date: e.date,
                        flags: DateFlags {
                            relative: e.relative,
                            short_time: e.short_time,
                            long_time: e.long_time,
                            short_date: e.short_date,
                            long_date: e.long_date,
                            day_of_week: e.day_of_week,
                        },
                    },
                ),
                _ => return None,
            };
            Some(Entity {
                offset,
                length,
                kind,
            })
        })
        .collect()
}

/// Where a forwarded message came from (`HistoryMessageForwarded`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Forward {
    /// The original sender (`fwd_from.from_id`).
    pub from: Option<PeerKey>,
    /// A forward of a forward (`forwardOfForward`: `saved_from_id` or
    /// `saved_from_name`): who it was saved from, and whether it was outgoing there.
    pub forward_of_forward: bool,
    pub saved_from: Option<PeerKey>,
    pub saved_out: bool,
    /// A hidden original sender (`from_name`), a channel post's signature.
    pub from_name: Option<String>,
    pub post_author: Option<String>,
    /// Who it was saved from when hidden (`saved_from_name`).
    pub saved_from_name: Option<String>,
    /// When it was saved (`saved_date`).
    pub saved_date: Option<i32>,
    /// The message this copy was saved from (`saved_from_peer`, `saved_from_msg_id`):
    /// the "go to original" button opens it.
    pub original: Option<(PeerKey, i32)>,
    /// When the original was sent (`fwd_from.date`).
    pub date: i32,
    /// The channel post it is (`fwd_from.channel_post`).
    pub channel_post: Option<i32>,
}

impl Forward {
    /// `Message::hasOutLayout` in Saved Messages: a forward is drawn as outgoing only
    /// when it came from `self_id` (or was saved from them, or was outgoing there).
    pub fn outgoing_in_saved(&self, self_id: PeerKey) -> bool {
        if self.forward_of_forward {
            self.saved_from == Some(self_id) || self.saved_out
        } else {
            self.from == Some(self_id)
        }
    }
}

pub(crate) fn parse<T: Deserializable>(raw: &Option<(i32, Vec<u8>)>) -> Option<T> {
    let (layer, bytes) = raw.as_ref()?;
    tdr_tl::from_stored(*layer, bytes)
}

/// The cached user object of a peer row.
pub fn user(row: &PeerRow) -> Option<enums::User> {
    parse(&row.raw)
}

pub fn message_info(row: &MessageRow) -> MessageInfo {
    match parse::<enums::Message>(&row.raw) {
        Some(enums::Message::Message(m)) => {
            let rich = m.rich_message.as_ref().map(crate::rich::flatten);
            let mut info = message_info_of(&m);
            if let Some(rich) = rich {
                if rich.photo.is_some() && info.media.is_none() {
                    info.media = Some(Media::Photo);
                }
                info.entities = rich.entities;
                info.rich_text = Some(rich.text);
            }
            info
        }
        Some(enums::Message::Service(m)) => MessageInfo {
            service: Some(
                match crate::gift_message::of_action(&m.action, m.id, m.date, &mut Vec::new()) {
                    Some(gift) => Service::Gift(Box::new(gift)),
                    None => service(&m.action),
                },
            ),
            // A pin names its message through the reply header.
            reply: m.reply_to.as_ref().and_then(reply_to),
            reactions: m.reactions.as_ref().and_then(reactions_of),
            reactions_possible: m.reactions_are_possible,
            ..Default::default()
        },
        _ => MessageInfo::default(),
    }
}

fn message_info_of(m: &tdr_tl::types::Message) -> MessageInfo {
    {
        MessageInfo {
            media: m.media.as_ref().and_then(media),
            service: m.media.as_ref().and_then(media_as_service),
            reactions_possible: true,
            edited: m.edit_date.is_some() && !m.edit_hide,
            edit_date: m.edit_date.filter(|_| !m.edit_hide),
            grouped_id: m.grouped_id,
            post: m.post,
            views: m.views,
            post_author: m.post_author.clone(),
            comments: m.replies.as_ref().and_then(|r| {
                let enums::MessageReplies::MessageReplies(r) = r;
                r.comments.then_some(r.replies)
            }),
            recent_repliers: m
                .replies
                .as_ref()
                .map(|r| {
                    let enums::MessageReplies::MessageReplies(r) = r;
                    r.recent_repliers
                        .iter()
                        .flatten()
                        .map(crate::convert::peer_key)
                        .collect()
                })
                .unwrap_or_default(),
            comments_channel: m.replies.as_ref().and_then(|r| {
                let enums::MessageReplies::MessageReplies(r) = r;
                r.channel_id.filter(|_| r.comments)
            }),
            reply: m.reply_to.as_ref().and_then(reply_to),
            forward: m.fwd_from.as_ref().map(|f| {
                let enums::MessageFwdHeader::MessageFwdHeader(f) = f;
                Forward {
                    from: f.from_id.as_ref().map(crate::convert::peer_key),
                    forward_of_forward: f.saved_from_id.is_some() || f.saved_from_name.is_some(),
                    saved_from: f.saved_from_id.as_ref().map(crate::convert::peer_key),
                    saved_out: f.saved_out,
                    from_name: f.from_name.clone(),
                    post_author: f.post_author.clone(),
                    saved_from_name: f.saved_from_name.clone(),
                    saved_date: f.saved_date,
                    original: f
                        .saved_from_peer
                        .as_ref()
                        .zip(f.saved_from_msg_id)
                        .map(|(p, id)| (crate::convert::peer_key(p), id)),
                    date: f.date,
                    channel_post: f.channel_post,
                }
            }),
            entities: m.entities.as_deref().map(entities).unwrap_or_default(),
            reactions: m.reactions.as_ref().and_then(reactions_of),
            invert_media: m.invert_media,
            pinned: m.pinned,
            noforwards: m.noforwards,
            markup: m.reply_markup.as_ref().map(markup),
            media_unread: m.media_unread,
            from_rank: m.from_rank.clone(),
            via_bot: m.via_bot_id,
            rich_text: None,
        }
    }
}

impl ReplyTo {
    /// A message with this reply belongs to the thread (or topic) of `root`.
    pub fn in_thread(&self, root: i32) -> bool {
        self.top_id == Some(root) || self.msg_id == Some(root)
    }
}

fn reply_to(h: &enums::MessageReplyHeader) -> Option<ReplyTo> {
    match h {
        enums::MessageReplyHeader::MessageReplyHeader(h) => Some(ReplyTo {
            msg_id: h.reply_to_msg_id,
            peer: h.reply_to_peer_id.as_ref().map(crate::convert::peer_key),
            top_id: h.reply_to_top_id,
            forum_topic: h.forum_topic,
            quote: h.quote_text.clone().filter(|_| h.quote),
            from: h.reply_from.as_ref().and_then(|f| {
                let enums::MessageFwdHeader::MessageFwdHeader(f) = f;
                f.from_id.as_ref().map(crate::convert::peer_key)
            }),
            from_name: h.reply_from.as_ref().and_then(|f| {
                let enums::MessageFwdHeader::MessageFwdHeader(f) = f;
                f.from_name.clone()
            }),
        }),
        _ => None,
    }
}

/// Media shown as a service message (`createServiceFromMtp`): a mention in a story,
/// or what destructed itself.
fn media_as_service(m: &enums::MessageMedia) -> Option<Service> {
    use enums::MessageMedia as M;
    let text = match m {
        M::Story(s) if s.via_mention => return Some(Service::StoryMention),
        M::Photo(p)
            if p.ttl_seconds.is_some() && !matches!(p.photo, Some(enums::Photo::Photo(_))) =>
        {
            "Expired photo"
        }
        M::Document(d)
            if d.ttl_seconds.is_some()
                && !matches!(d.document, Some(enums::Document::Document(_))) =>
        {
            match (d.video, d.voice, d.round) {
                (true, _, _) => "Expired video",
                (_, true, _) => "Voice message expired",
                (_, _, true) => "Round message expired",
                _ => "Empty Message",
            }
        }
        _ => return None,
    };
    Some(Service::Custom { text: text.into() })
}

fn media(m: &enums::MessageMedia) -> Option<Media> {
    use enums::MessageMedia as M;
    Some(match m {
        M::Empty | M::WebPage(_) => return None,
        M::Photo(p) => {
            // An expired self-destructing photo has none.
            p.photo.as_ref()?;
            Media::Photo
        }
        M::Document(d) => {
            let Some(enums::Document::Document(doc)) = &d.document else {
                return None;
            };
            document(doc, d.voice, d.round, d.video)
        }
        M::Geo(_) => Media::Location,
        M::GeoLive(_) => Media::LiveLocation,
        M::Venue(v) => Media::Venue(v.title.clone()),
        M::Contact(_) => Media::Contact,
        M::Poll(p) => {
            let enums::Poll::Poll(poll) = &p.poll;
            let enums::TextWithEntities::TextWithEntities(q) = &poll.question;
            Media::Poll(q.text.clone())
        }
        M::Dice(d) => Media::Dice(d.emoticon.clone()),
        M::Game(g) => {
            let enums::Game::Game(game) = &g.game;
            Media::Game(game.title.clone())
        }
        M::Invoice(i) => Media::Invoice(i.title.clone()),
        M::Story(_) => Media::Story,
        M::Giveaway(g) => Media::Giveaway {
            one: g.quantity == 1,
            results: false,
        },
        M::GiveawayResults(g) => Media::Giveaway {
            one: g.winners_count == 1,
            results: true,
        },
        M::PaidMedia(_) => Media::Paid,
        M::ToDo(_) => Media::Checklist,
        _ => Media::Other,
    })
}

fn document(doc: &tdr_tl::types::Document, voice: bool, round: bool, video: bool) -> Media {
    use enums::DocumentAttribute as A;
    let mut file_name = None;
    let mut audio = None;
    let mut sticker = None;
    let mut animated = false;
    let mut is_video = video;
    let mut is_round = round;
    let mut is_voice = voice;
    for attribute in &doc.attributes {
        match attribute {
            A::Filename(f) => file_name = Some(f.file_name.clone()),
            A::Audio(a) => {
                is_voice |= a.voice;
                let title = match (&a.performer, &a.title) {
                    (Some(p), Some(t)) if !p.is_empty() && !t.is_empty() => format!("{p} – {t}"),
                    (_, Some(t)) if !t.is_empty() => t.clone(),
                    _ => String::new(),
                };
                audio = Some(title);
            }
            A::Sticker(s) => sticker = Some(s.alt.clone()),
            A::Animated => animated = true,
            A::Video(v) => {
                is_video = true;
                is_round |= v.round_message;
            }
            _ => {}
        }
    }
    if is_voice {
        Media::VoiceMessage
    } else if is_round {
        Media::VideoMessage
    } else if let Some(emoji) = sticker {
        Media::Sticker(emoji)
    } else if animated {
        Media::Gif
    } else if is_video {
        Media::Video
    } else if let Some(title) = audio {
        Media::Audio(if title.is_empty() {
            file_name.unwrap_or_default()
        } else {
            title
        })
    } else {
        Media::File(file_name.unwrap_or_default())
    }
}

/// Whether a service message has a text or a card here (`tdr probe message-types`).
pub fn draws_action(action: &enums::MessageAction) -> bool {
    !matches!(service(action), Service::Other)
        || crate::gift_message::of_action(action, 1, 0, &mut Vec::new()).is_some()
}

fn service(action: &enums::MessageAction) -> Service {
    use enums::MessageAction as A;
    match action {
        A::ChatCreate(a) => Service::ChatCreate {
            title: a.title.clone(),
        },
        A::ChannelCreate(a) => Service::ChannelCreate {
            title: a.title.clone(),
        },
        A::ChatEditTitle(a) => Service::EditTitle {
            title: a.title.clone(),
        },
        A::ChatEditPhoto(_) => Service::EditPhoto,
        A::ChatDeletePhoto => Service::DeletePhoto,
        A::ChatAddUser(a) => Service::AddUsers {
            users: a.users.clone(),
        },
        A::ChatDeleteUser(a) => Service::DeleteUser { user: a.user_id },
        A::ChatJoinedByLink(_) => Service::JoinedByLink,
        A::ChatJoinedByRequest => Service::JoinedByRequest,
        A::ChangeCommunity(a) => Service::ChangeCommunity {
            community: a.community_id,
        },
        A::ChatJoinedViaCommunity(a) => Service::JoinedViaCommunity {
            community: a.community_id,
        },
        A::ChatMigrateTo(_) | A::ChannelMigrateFrom(_) => Service::Migrated,
        A::PinMessage => Service::PinMessage,
        A::HistoryClear => Service::HistoryClear,
        A::PhoneCall(a) => Service::Call {
            video: a.video,
            missed: matches!(
                a.reason,
                Some(enums::PhoneCallDiscardReason::Missed | enums::PhoneCallDiscardReason::Busy)
            ),
            duration: a.duration,
        },
        A::GroupCall(a) => Service::GroupCall {
            ended: a.duration.is_some(),
            duration: a.duration,
        },
        A::InviteToGroupCall(a) => Service::InviteToGroupCall {
            users: a.users.clone(),
        },
        A::SetMessagesTTL(a) => Service::SetTtl { period: a.period },
        A::TopicCreate(a) => Service::TopicCreate {
            title: a.title.clone(),
        },
        A::TopicEdit(a) => Service::TopicEdit {
            title: a.title.clone(),
            icon_changed: a.icon_emoji_id.is_some() && a.title.is_none(),
            closed: a.closed,
            hidden: a.hidden,
        },
        A::CustomAction(a) => Service::Custom {
            text: a.message.clone(),
        },
        A::BotAllowed(a) => Service::BotAllowed {
            domain: a.domain.clone(),
        },
        A::GameScore(a) => Service::GameScore { score: a.score },
        A::BoostApply(a) => Service::BoostApply { boosts: a.boosts },
        A::ScreenshotTaken => Service::ScreenshotTaken,
        A::ContactSignUp => Service::ContactSignUp,
        A::ConferenceCall(a) => Service::Conference {
            missed: a.missed,
            active: a.active,
            duration: a.duration,
        },
        _ => match crate::service_action::of_action(action) {
            Some(action) => Service::Action(Box::new(action)),
            None => Service::Other,
        },
    }
}

/// What kind of chat a peer is (`ChatTypeIcon`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PeerKind {
    #[default]
    User,
    Bot,
    Group,
    Channel,
}

/// A user's last-seen state (`Data::LastseenStatus`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lastseen {
    Online { until: i32 },
    Offline { was: i32 },
    Recently,
    WithinWeek,
    WithinMonth,
    LongAgo,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PeerInfo {
    pub kind: PeerKind,
    /// A deleted account (`user.deleted`: `isInaccessible`).
    pub deleted: bool,
    /// The color index the peer chose (`peerColor.color`, 0..=6 are the basic ones).
    pub color: Option<u8>,
    /// Members of a group or subscribers of a channel, when the object carries it.
    pub members: Option<i32>,
    pub lastseen: Option<Lastseen>,
    /// Small userpic: photo id and the DC that stores it.
    pub photo: Option<(i64, i32)>,
    pub verified: bool,
    /// The emoji status's custom emoji, while it lasts (drawn instead of the
    /// Premium star).
    pub emoji_status: Option<i64>,
    /// A group or channel we are not in (left, kicked, never joined): tdesktop
    /// keeps it out of the chat list (`amIn`).
    pub left: bool,
    /// A Telegram Premium user.
    pub premium: bool,
    pub first_name: Option<String>,
    /// A user in the contacts.
    pub contact: bool,
    /// A user's phone number (digits), when visible.
    pub phone: Option<String>,
    /// A basic group upgraded to a supergroup (`migrated_to`): tdesktop leaves it out
    /// of the chat list (`History::shouldBeInChatList`), the supergroup goes on.
    pub migrated: bool,
    /// A channel we may post to (`ChannelData::canPostMessages`: its creator or an
    /// admin with `post_messages`); groups and users are always writable here.
    pub can_post: bool,
    /// A channel taking direct messages (`broadcast_messages_allowed` with a linked
    /// monoforum): the "Direct Messages" button under its feed.
    pub direct_messages: bool,
    /// We made the group or channel (`amCreator`), or are its admin.
    pub creator: bool,
    pub admin: bool,
    /// `canDeleteMessages`: the creator, or an admin with `delete_messages`.
    pub delete_messages: bool,
    /// `canEditMessages`: the same with `edit_messages`.
    pub edit_messages: bool,
    /// It has a username (`isPublic`).
    pub public: bool,
    /// Its content can't be forwarded or saved (`noforwards`).
    pub noforwards: bool,
    /// Joining it needs an admin's approval (`join_request`).
    pub join_request: bool,
    /// A group with topics (`forum`).
    pub forum: bool,
    /// `canManageGroupCall`: the creator, or an admin with `manage_call`.
    pub manage_call: bool,
    /// A video chat goes on with nobody in it (`call_active`, not
    /// `call_not_empty`): anyone may join it from the top bar.
    pub call_empty: bool,
    /// We are its anonymous admin (`amAnonymous`): we post as the group.
    pub anonymous: bool,
    /// A bot with a main mini app (`hasMainApp`): "Open" in the search.
    pub main_app: bool,
    /// A bot's monthly users (`botInfo->activeUsers`).
    pub active_users: Option<i32>,
    /// The icon (custom emoji) of an organization's own verification
    /// (`botVerification`), before the name.
    pub bot_verification: Option<i64>,
    /// Its stories are in the archive (`stories_hidden`).
    pub stories_hidden: bool,
    /// It had a story when this object came (`stories_max_id`).
    pub recent_story: bool,
    pub send: SendBans,
    /// The community it belongs to (`linked_community_id`).
    pub linked_community: Option<i64>,
    /// It is a community itself: whether its chats are one item in the chat
    /// list (`collapsed_in_dialogs`).
    pub community: Option<bool>,
    /// `canManageTopics`: the creator, or an admin with `manage_topics`.
    pub manage_topics: bool,
}

/// What can be sent to a chat (`ChatRestriction::Send...`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendKind {
    /// Texts, and what has no right of its own (`SendOther`).
    Other,
    Photos,
    Videos,
    Rounds,
    Music,
    Voices,
    Files,
    Stickers,
    Gifs,
    Games,
    Inline,
    Polls,
}

/// Whom a ban is for (`RestrictionCheckResult`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Banned {
    Everyone,
    /// Us alone, until then (`None`: forever).
    Us(Option<i32>),
}

/// What a group doesn't let us send (`PeerData::amRestricted`): its members'
/// rights and our own restrictions. Its admins may send everything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SendBans {
    all: u16,
    ours: u16,
    until: i32,
    /// Slow mode is on for us (`slowmodeApplied`).
    pub slowmode: bool,
}

impl SendBans {
    pub fn new(
        all: Option<&enums::ChatBannedRights>,
        ours: Option<&enums::ChatBannedRights>,
        slowmode: bool,
    ) -> Self {
        let bits = |r: Option<&enums::ChatBannedRights>| {
            r.map_or(0, |enums::ChatBannedRights::ChatBannedRights(r)| {
                [
                    (r.send_plain || r.send_messages, SendKind::Other),
                    (r.send_photos, SendKind::Photos),
                    (r.send_videos, SendKind::Videos),
                    (r.send_roundvideos, SendKind::Rounds),
                    (r.send_audios, SendKind::Music),
                    (r.send_voices, SendKind::Voices),
                    (r.send_docs, SendKind::Files),
                    (r.send_stickers, SendKind::Stickers),
                    (r.send_gifs, SendKind::Gifs),
                    (r.send_games, SendKind::Games),
                    (r.send_inline, SendKind::Inline),
                    (r.send_polls, SendKind::Polls),
                ]
                .into_iter()
                .filter(|(banned, _)| *banned)
                .fold(0, |bits, (_, kind)| bits | 1 << kind as u16)
            })
        };
        SendBans {
            all: bits(all),
            ours: bits(ours),
            until: ours.map_or(0, |enums::ChatBannedRights::ChatBannedRights(r)| {
                r.until_date
            }),
            slowmode,
        }
    }

    /// Everyone's bans of these kinds.
    pub fn everyone(kinds: &[SendKind]) -> Self {
        SendBans {
            all: kinds.iter().fold(0, |bits, k| bits | 1 << *k as u16),
            ..Default::default()
        }
    }

    pub fn of(&self, kind: SendKind) -> Option<Banned> {
        let bit = 1 << kind as u16;
        if self.all & bit != 0 {
            return Some(Banned::Everyone);
        }
        // `IsRestrictedForever`.
        (self.ours & bit != 0)
            .then(|| Banned::Us(Some(self.until).filter(|u| *u > 0 && *u != i32::MAX)))
    }
}

fn color(c: &Option<enums::PeerColor>) -> Option<u8> {
    match c {
        Some(enums::PeerColor::PeerColor(c)) => c.color.and_then(|v| u8::try_from(v).ok()),
        _ => None,
    }
}

pub fn peer_info(row: &PeerRow) -> PeerInfo {
    use tdr_storage::PeerKind as K;
    match row.key.kind {
        K::User => match parse::<enums::User>(&row.raw) {
            Some(enums::User::User(u)) => PeerInfo {
                kind: if u.bot { PeerKind::Bot } else { PeerKind::User },
                color: color(&u.color),
                members: None,
                lastseen: u.status.as_ref().map(|s| match s {
                    enums::UserStatus::Online(o) => Lastseen::Online { until: o.expires },
                    enums::UserStatus::Offline(o) => Lastseen::Offline { was: o.was_online },
                    enums::UserStatus::Recently(_) => Lastseen::Recently,
                    enums::UserStatus::LastWeek(_) => Lastseen::WithinWeek,
                    enums::UserStatus::LastMonth(_) => Lastseen::WithinMonth,
                    enums::UserStatus::Empty => Lastseen::LongAgo,
                }),
                photo: match &u.photo {
                    Some(enums::UserProfilePhoto::UserProfilePhoto(p)) => {
                        Some((p.photo_id, p.dc_id))
                    }
                    _ => None,
                },
                deleted: u.deleted,
                verified: u.verified,
                emoji_status: u.emoji_status.as_ref().and_then(status_document),
                premium: u.premium,
                first_name: u.first_name.clone(),
                contact: u.contact,
                phone: u.phone.clone(),
                left: false,
                migrated: false,
                can_post: true,
                direct_messages: false,
                creator: false,
                admin: false,
                delete_messages: false,
                edit_messages: false,
                public: u.username.is_some() || u.usernames.as_ref().is_some_and(|l| !l.is_empty()),
                noforwards: false,
                join_request: false,
                forum: false,
                manage_call: false,
                call_empty: false,
                anonymous: false,
                main_app: u.bot_has_main_app,
                active_users: u.bot_active_users,
                bot_verification: u.bot_verification_icon,
                stories_hidden: u.stories_hidden,
                recent_story: u.stories_max_id.is_some(),
                send: SendBans::default(),
                linked_community: u.linked_community_id,
                community: None,
                manage_topics: false,
            },
            _ => PeerInfo::default(),
        },
        K::Chat | K::Channel => match parse::<enums::Chat>(&row.raw) {
            Some(enums::Chat::Chat(c)) => PeerInfo {
                kind: PeerKind::Group,
                left: c.left || c.deactivated,
                members: Some(c.participants_count),
                photo: chat_photo(&c.photo),
                migrated: c.migrated_to.is_some(),
                can_post: true,
                creator: c.creator,
                admin: c.creator || c.admin_rights.is_some(),
                delete_messages: c.creator
                    || c.admin_rights.as_ref().is_some_and(|r| {
                        let enums::ChatAdminRights::ChatAdminRights(r) = r;
                        r.delete_messages
                    }),
                edit_messages: c.creator
                    || c.admin_rights.as_ref().is_some_and(|r| {
                        let enums::ChatAdminRights::ChatAdminRights(r) = r;
                        r.edit_messages
                    }),
                noforwards: c.noforwards,
                send: if c.creator || c.admin_rights.is_some() {
                    SendBans::default()
                } else {
                    SendBans::new(c.default_banned_rights.as_ref(), None, false)
                },
                manage_call: c.creator
                    || c.admin_rights.as_ref().is_some_and(|r| {
                        let enums::ChatAdminRights::ChatAdminRights(r) = r;
                        r.manage_call
                    }),
                call_empty: c.call_active && !c.call_not_empty,
                ..Default::default()
            },
            Some(enums::Chat::Channel(c)) => PeerInfo {
                kind: if c.broadcast {
                    PeerKind::Channel
                } else {
                    PeerKind::Group
                },
                color: color(&c.color),
                left: c.left,
                can_post: !c.broadcast
                    || c.creator
                    || c.admin_rights.as_ref().is_some_and(|r| {
                        let enums::ChatAdminRights::ChatAdminRights(r) = r;
                        r.post_messages
                    }),
                direct_messages: c.broadcast
                    && c.broadcast_messages_allowed
                    && c.linked_monoforum_id.is_some(),
                creator: c.creator,
                admin: c.creator || c.admin_rights.is_some(),
                delete_messages: c.creator
                    || c.admin_rights.as_ref().is_some_and(|r| {
                        let enums::ChatAdminRights::ChatAdminRights(r) = r;
                        r.delete_messages
                    }),
                edit_messages: c.creator
                    || c.admin_rights.as_ref().is_some_and(|r| {
                        let enums::ChatAdminRights::ChatAdminRights(r) = r;
                        r.edit_messages
                    }),
                public: c.username.is_some() || c.usernames.as_ref().is_some_and(|u| !u.is_empty()),
                noforwards: c.noforwards,
                send: if c.broadcast || c.creator || c.admin_rights.is_some() {
                    SendBans::default()
                } else {
                    SendBans::new(
                        c.default_banned_rights.as_ref(),
                        c.banned_rights.as_ref(),
                        c.slowmode_enabled,
                    )
                },
                join_request: c.join_request,
                forum: c.forum,
                anonymous: c.admin_rights.as_ref().is_some_and(|r| {
                    let enums::ChatAdminRights::ChatAdminRights(r) = r;
                    r.anonymous
                }),
                manage_call: c.creator
                    || c.admin_rights.as_ref().is_some_and(|r| {
                        let enums::ChatAdminRights::ChatAdminRights(r) = r;
                        r.manage_call
                    }),
                call_empty: c.call_active && !c.call_not_empty,
                // Most objects come without it: the last known one.
                members: c.participants_count.or(row.members),
                photo: chat_photo(&c.photo),
                verified: c.verified,
                emoji_status: c.emoji_status.as_ref().and_then(status_document),
                bot_verification: c.bot_verification_icon,
                stories_hidden: c.stories_hidden,
                recent_story: c.stories_max_id.is_some(),
                linked_community: c.linked_community_id,
                manage_topics: c.creator
                    || c.admin_rights.as_ref().is_some_and(|r| {
                        let enums::ChatAdminRights::ChatAdminRights(r) = r;
                        r.manage_topics
                    }),
                ..Default::default()
            },
            Some(enums::Chat::Community(c)) => PeerInfo {
                kind: PeerKind::Group,
                left: c.left,
                photo: chat_photo(&c.photo),
                creator: c.creator,
                admin: c.creator || c.admin_rights.is_some(),
                community: Some(c.collapsed_in_dialogs),
                ..Default::default()
            },
            Some(enums::Chat::CommunityForbidden(_)) => PeerInfo {
                kind: PeerKind::Group,
                left: true,
                community: Some(false),
                ..Default::default()
            },
            // `chatForbidden`, `channelForbidden`: not ours any more.
            Some(_) => PeerInfo {
                kind: PeerKind::Group,
                left: true,
                ..Default::default()
            },
            None => PeerInfo {
                kind: PeerKind::Group,
                ..Default::default()
            },
        },
    }
}

/// The reactions a group or channel allows (`Data::AllowedReactions`, from
/// its full info's `available_reactions`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AllowedKind {
    /// These only (`chatReactionsSome`; empty: none at all).
    Some(Vec<ReactionKey>),
    /// The server's reactions, no custom emoji (`chatReactionsAll`).
    Default,
    /// Custom emoji too (`allow_custom`).
    All,
}

impl Default for AllowedKind {
    fn default() -> Self {
        AllowedKind::Some(Vec::new())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AllowedReactions {
    pub kind: AllowedKind,
    /// `reactions_limit`: how many different ones a message may have.
    pub max: Option<i32>,
    /// `paid_reactions_available`.
    pub paid: bool,
}

impl AllowedReactions {
    /// Private chats allow everything.
    pub fn all() -> Self {
        Self {
            kind: AllowedKind::All,
            ..Default::default()
        }
    }

    fn parse(value: Option<&enums::ChatReactions>, max: Option<i32>, paid: bool) -> Self {
        let kind = match value {
            Some(enums::ChatReactions::All(a)) if a.allow_custom => AllowedKind::All,
            Some(enums::ChatReactions::All(_)) => AllowedKind::Default,
            Some(enums::ChatReactions::Some(s)) => {
                AllowedKind::Some(s.reactions.iter().filter_map(ReactionKey::of).collect())
            }
            Some(enums::ChatReactions::None) | None => AllowedKind::Some(Vec::new()),
        };
        Self { kind, max, paid }
    }
}

/// What the full info of a group or channel says (`channelFull`), as far as the
/// window uses it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FullInfo {
    pub members: Option<i32>,
    /// `stargiftsAvailable`: the gift button under a channel.
    pub stargifts: bool,
    /// `paid_messages_available`.
    pub paid_messages: bool,
    /// The discussion group of a channel (or the channel of a group).
    pub linked_chat: Option<i64>,
    /// The basic group a supergroup was made from (`PeerData::migrateFrom`).
    pub migrated_from: Option<tdr_storage::PeerKey>,
    pub pinned_msg_id: Option<i32>,
    pub online: Option<i32>,
    /// `canViewMembers`.
    pub can_view_participants: bool,
    pub reactions: AllowedReactions,
    /// Whom we post as by default (`default_send_as`).
    pub default_send_as: Option<tdr_storage::PeerKey>,
}

/// A chat's own background (`WallPaper`, `Data::WallPaper`): its colors
/// (one to four), the gradient's rotation, the pattern's intensity (negative
/// on a dark one: the pattern shows the colors through black), and its file:
/// a pattern (`.tgv`, gzipped SVG) or a picture.
#[derive(Debug, Clone)]
pub struct Wallpaper {
    pub colors: Vec<u32>,
    pub rotation: i32,
    pub intensity: i32,
    pub pattern: bool,
    pub blur: bool,
    pub document: Option<enums::Document>,
}

pub fn wallpaper(w: &enums::WallPaper) -> Option<Wallpaper> {
    let (settings, pattern, document) = match w {
        enums::WallPaper::WallPaper(w) => (&w.settings, w.pattern, Some(w.document.clone())),
        enums::WallPaper::NoFile(w) => (&w.settings, false, None),
    };
    let s = settings
        .as_ref()
        .map(|enums::WallPaperSettings::WallPaperSettings(s)| s);
    let colors: Vec<u32> = s
        .map(|s| {
            [
                s.background_color,
                s.second_background_color,
                s.third_background_color,
                s.fourth_background_color,
            ]
            .into_iter()
            .flatten()
            .map(|c| c as u32 & 0xff_ff_ff)
            .collect()
        })
        .unwrap_or_default();
    if colors.is_empty() && document.is_none() {
        return None;
    }
    Some(Wallpaper {
        colors,
        rotation: s.and_then(|s| s.rotation).unwrap_or(0),
        intensity: s.and_then(|s| s.intensity).unwrap_or(50),
        pattern,
        blur: s.is_some_and(|s| s.blur),
        document,
    })
}

/// A channel's own background from its cached full info.
pub fn full_wallpaper(raw: &Option<(i32, Vec<u8>)>) -> Option<Wallpaper> {
    match parse::<enums::ChatFull>(raw)? {
        enums::ChatFull::ChannelFull(c) => c.wallpaper.as_ref().and_then(wallpaper),
        _ => None,
    }
}

/// The button by a bot's message field (`UserData::botInfo`): its mini app's, or
/// "Menu" with the bot's commands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BotMenu {
    pub text: String,
    /// The mini app (empty: the button shows the commands).
    pub url: String,
    pub commands: Vec<BotCommand>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BotCommand {
    /// Without the slash.
    pub command: String,
    pub description: String,
}

/// From the cached full info (`Storage::peer_full`, `userFull.bot_info`); `None`
/// without an app and commands.
pub fn bot_menu(raw: &Option<(i32, Vec<u8>)>) -> Option<BotMenu> {
    let enums::UserFull::UserFull(full) = parse::<enums::UserFull>(raw)?;
    let enums::BotInfo::BotInfo(info) = full.bot_info.as_ref()?;
    let (text, url) = match info.menu_button.as_ref() {
        Some(enums::BotMenuButton::BotMenuButton(b)) => (b.text.clone(), b.url.clone()),
        _ => Default::default(),
    };
    let commands: Vec<BotCommand> = (info.commands.iter().flatten())
        .map(|enums::BotCommand::BotCommand(c)| BotCommand {
            command: c.command.clone(),
            description: c.description.clone(),
        })
        .collect();
    (!url.is_empty() || !commands.is_empty()).then_some(BotMenu {
        text,
        url,
        commands,
    })
}

/// A chat of a community (`communityPeer`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommunityPeer {
    pub peer: tdr_storage::PeerKey,
    /// Hidden from who isn't in it (`visible` is false).
    pub hidden: bool,
    /// Its messages can be read without joining (`can_view_history`).
    pub viewable: bool,
}

/// What `communityFull` tells: the community's chats and the requests to add more.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommunityInfo {
    pub about: String,
    pub peers: Vec<CommunityPeer>,
    pub requests: i32,
}

pub fn community_info(raw: &Option<(i32, Vec<u8>)>) -> Option<CommunityInfo> {
    let enums::ChatFull::CommunityFull(c) = parse::<enums::ChatFull>(raw)? else {
        return None;
    };
    Some(CommunityInfo {
        about: c.about.clone(),
        peers: c
            .linked_peers
            .iter()
            .map(|enums::CommunityPeer::CommunityPeer(p)| CommunityPeer {
                peer: crate::convert::peer_key(&p.peer),
                hidden: p.visible == Some(false),
                viewable: p.can_view_history,
            })
            .collect(),
        requests: c.peer_link_requests_pending.unwrap_or(0),
    })
}

pub fn full_info(raw: &Option<(i32, Vec<u8>)>) -> Option<FullInfo> {
    match parse::<enums::ChatFull>(raw)? {
        enums::ChatFull::ChannelFull(c) => Some(FullInfo {
            members: c.participants_count,
            stargifts: c.stargifts_available,
            paid_messages: c.paid_messages_available,
            linked_chat: c.linked_chat_id,
            migrated_from: c.migrated_from_chat_id.map(tdr_storage::PeerKey::chat),
            pinned_msg_id: c.pinned_msg_id,
            online: c.online_count,
            can_view_participants: c.can_view_participants,
            reactions: AllowedReactions::parse(
                c.available_reactions.as_ref(),
                c.reactions_limit,
                c.paid_reactions_available,
            ),
            default_send_as: c.default_send_as.as_ref().map(crate::convert::peer_key),
        }),
        enums::ChatFull::ChatFull(c) => Some(FullInfo {
            pinned_msg_id: c.pinned_msg_id,
            reactions: AllowedReactions::parse(
                c.available_reactions.as_ref(),
                c.reactions_limit,
                false,
            ),
            ..Default::default()
        }),
        enums::ChatFull::CommunityFull(_) => Some(FullInfo::default()),
    }
}

/// The peer's username from its cached object (rows cached before usernames lists
/// were read keep only the plain `username` in their column).
pub fn username(row: &PeerRow) -> Option<String> {
    use tdr_storage::PeerKind as K;
    match row.key.kind {
        K::User => match parse::<enums::User>(&row.raw) {
            Some(enums::User::User(u)) => {
                crate::convert::primary_username(u.username.as_ref(), u.usernames.as_deref())
            }
            _ => None,
        },
        K::Channel => match parse::<enums::Chat>(&row.raw) {
            Some(enums::Chat::Channel(c)) => {
                crate::convert::primary_username(c.username.as_ref(), c.usernames.as_deref())
            }
            _ => None,
        },
        K::Chat => None,
    }
    .or_else(|| row.username.clone().filter(|u| !u.is_empty()))
}

fn chat_photo(p: &enums::ChatPhoto) -> Option<(i64, i32)> {
    match p {
        enums::ChatPhoto::ChatPhoto(p) => Some((p.photo_id, p.dc_id)),
        enums::ChatPhoto::Empty => None,
    }
}

/// `SpoilerLoginCode`'s pattern: the first code of digits and dashes in `text`,
/// `min_length` to 8 characters long, starting and ending with a digit, not inside a
/// word (`(?<![\w\-#])(\d[\d\-]{min-2,6}\d)(?!\w\-)`). Its byte range.
pub fn login_code(text: &str, min_length: usize) -> Option<std::ops::Range<usize>> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let inner_min = min_length.saturating_sub(2);
    for start in 0..chars.len() {
        let (_, first) = chars[start];
        if !first.is_ascii_digit() {
            continue;
        }
        if start > 0 {
            let prev = chars[start - 1].1;
            if word(prev) || prev == '-' || prev == '#' {
                continue;
            }
        }
        // Greedy: the longest run of digits and dashes first.
        let mut run = 0;
        while run < 6
            && start + 1 + run < chars.len()
            && (chars[start + 1 + run].1.is_ascii_digit() || chars[start + 1 + run].1 == '-')
        {
            run += 1;
        }
        for inner in (inner_min..=run).rev() {
            let last = start + 1 + inner;
            if last >= chars.len() || !chars[last].1.is_ascii_digit() {
                continue;
            }
            // `(?!\w\-)`: not followed by a word character and a dash.
            let after = (chars.get(last + 1), chars.get(last + 2));
            if let (Some((_, a)), Some((_, '-'))) = after
                && word(*a)
            {
                continue;
            }
            let end = chars.get(last + 1).map_or(text.len(), |(i, _)| *i);
            return Some(chars[start].0..end);
        }
    }
    None
}

/// The custom emoji of an emoji status, unless it has expired
/// (`emojiStatusUntil`; collectible gifts show their emoji too).
pub fn status_document(status: &enums::EmojiStatus) -> Option<i64> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    match status {
        enums::EmojiStatus::EmojiStatus(s) => {
            (s.until.is_none_or(|u| i64::from(u) > now)).then_some(s.document_id)
        }
        enums::EmojiStatus::Collectible(s) => {
            (s.until.is_none_or(|u| i64::from(u) > now)).then_some(s.document_id)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn saved_messages_layout_like_tdesktop() {
        let me = PeerKey::user(1);
        let other = PeerKey::user(2);
        let fwd = |from, fof, saved_from, saved_out| Forward {
            from,
            forward_of_forward: fof,
            saved_from,
            saved_out,
            ..Default::default()
        };
        // Forwarded from someone else: incoming; from yourself: outgoing.
        assert!(!fwd(Some(other), false, None, false).outgoing_in_saved(me));
        assert!(fwd(Some(me), false, None, false).outgoing_in_saved(me));
        // A forward of a forward: by who it was saved from, or its outgoing flag.
        assert!(fwd(Some(other), true, Some(me), false).outgoing_in_saved(me));
        assert!(fwd(Some(other), true, Some(other), true).outgoing_in_saved(me));
        assert!(!fwd(Some(me), true, Some(other), false).outgoing_in_saved(me));
    }

    use super::*;
    use tdr_storage::PeerKey;
    use tdr_tl::{Serializable, types};

    #[test]
    fn entity_offsets_are_utf16() {
        // "😀" is two UTF-16 units and four bytes; "ж" one unit and two bytes.
        let text = "😀 жbold";
        let e = |offset, length| Entity {
            offset,
            length,
            kind: EntityKind::Bold,
        };
        assert_eq!(e(4, 4).byte_range(text), Some(7..11));
        assert_eq!(e(0, 2).byte_range(text), Some(0..4));
        assert_eq!(e(3, 1).byte_range(text), Some(5..7));
        assert_eq!(e(4, 10).byte_range(text), None);
        assert_eq!(e(2, 0).byte_range(text), None);
    }

    fn row_with(message: enums::Message) -> MessageRow {
        MessageRow {
            peer: PeerKey::user(1),
            id: 1,
            date: 0,
            from: None,
            out: false,
            text: String::new(),
            raw: Some((tdr_tl::LAYER, message.to_bytes())),
        }
    }

    fn voice_document() -> enums::Document {
        types::Document {
            id: 1,
            access_hash: 0,
            file_reference: Default::default(),
            date: 0,
            mime_type: "audio/ogg".into(),
            size: 10,
            thumbs: None,
            video_thumbs: None,
            dc_id: 2,
            attributes: vec![
                types::DocumentAttributeAudio {
                    voice: true,
                    duration: 3,
                    title: None,
                    performer: None,
                    waveform: None,
                }
                .into(),
            ],
        }
        .into()
    }

    #[test]
    fn service_and_media_from_raw() {
        let service = types::MessageService {
            out: false,
            mentioned: false,
            media_unread: false,
            reactions_are_possible: false,
            silent: false,
            post: false,
            legacy: false,
            id: 5,
            from_id: None,
            peer_id: types::PeerChat { chat_id: 3 }.into(),
            saved_peer_id: None,
            reply_to: None,
            date: 0,
            action: types::MessageActionChatAddUser { users: vec![7, 8] }.into(),
            reactions: None,
            ttl_period: None,
        };
        let info = message_info(&row_with(service.into()));
        assert_eq!(info.service, Some(Service::AddUsers { users: vec![7, 8] }));

        let media = types::MessageMediaDocument {
            nopremium: false,
            spoiler: false,
            video: false,
            round: false,
            voice: true,
            document: Some(voice_document()),
            alt_documents: None,
            video_cover: None,
            video_timestamp: None,
            ttl_seconds: None,
        };
        assert_eq!(super::media(&media.into()), Some(Media::VoiceMessage));
        // Rows of an older layer are read with this one's schema; rows of a
        // newer layer, or that this schema can't read whole, are not parsed.
        let mut older = row_with(service_into_message());
        older.raw.as_mut().unwrap().0 -= 3;
        assert_ne!(message_info(&older), MessageInfo::default());
        let mut newer = row_with(service_into_message());
        newer.raw.as_mut().unwrap().0 += 1;
        assert_eq!(message_info(&newer), MessageInfo::default());
        let mut longer = row_with(service_into_message());
        longer.raw.as_mut().unwrap().1.extend_from_slice(&[0; 4]);
        assert_eq!(message_info(&longer), MessageInfo::default());
    }

    fn service_into_message() -> enums::Message {
        types::MessageService {
            out: false,
            mentioned: false,
            media_unread: false,
            reactions_are_possible: false,
            silent: false,
            post: false,
            legacy: false,
            id: 6,
            from_id: None,
            peer_id: types::PeerChat { chat_id: 3 }.into(),
            saved_peer_id: None,
            reply_to: None,
            date: 0,
            action: enums::MessageAction::PinMessage,
            reactions: None,
            ttl_period: None,
        }
        .into()
    }

    #[test]
    fn login_codes_like_tdesktop() {
        let code = |t: &str| login_code(t, 5).map(|r| t[r].to_string());
        assert_eq!(
            code("Login code: 12345. Do not give it"),
            Some("12345".into())
        );
        assert_eq!(code("Код: 52-118"), Some("52-118".into()));
        // Too short, inside words, after a hash.
        assert_eq!(code("Code 1234"), None);
        assert_eq!(code("id a12345"), None);
        assert_eq!(code("#12345"), None);
        // A longer run is cut at eight characters ending with a digit.
        assert_eq!(code("123456789012"), Some("12345678".into()));
        assert_eq!(code("7xeY_4JeM-k"), None);
    }
}
