//! Service messages beside the plain ones of a group (`describe::Service`) and
//! those about gifts: payments, giveaways, themes, checklists and the like.

use tdr_storage::PeerKey;
use tdr_tl::enums;

use crate::convert::peer_key;
use crate::gift_message::Price;
use crate::media::{PhotoRef, photo_ref};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// `messageActionPaymentSent`.
    Paid {
        cost: Price,
        recurring_init: bool,
        recurring_used: bool,
    },
    /// `messageActionPaymentSentMe`.
    BotPaid {
        cost: Price,
        recurring: bool,
    },
    Refunded {
        peer: PeerKey,
        cost: Price,
    },
    /// Documents of Telegram Passport, by their names in the text.
    Documents(Vec<&'static str>),
    Proximity {
        from: PeerKey,
        to: PeerKey,
        meters: i32,
    },
    CallScheduled {
        date: i32,
    },
    /// An emoji's theme, or none when empty.
    Theme(String),
    /// "Title #123".
    GiftTheme(String),
    WebViewData(String),
    SuggestedPhoto {
        photo: Option<PhotoRef>,
        video: bool,
    },
    SharedPeers(Vec<PeerKey>),
    Wallpaper {
        same: bool,
        both: bool,
        /// It can be set by the one who got it.
        id: i64,
    },
    /// Stars, or 0 for Premium.
    GiveawayLaunch {
        stars: i64,
    },
    GiveawayResults {
        stars: bool,
        winners: i32,
        unclaimed: i32,
    },
    MessagesRefunded {
        stars: i64,
    },
    MessagesPrice {
        stars: i64,
        broadcast: bool,
    },
    TodoDone {
        completed: Vec<i32>,
        incompleted: Vec<i32>,
    },
    TodoAppended(Vec<String>),
    PostDecision {
        rejected: bool,
        too_low: bool,
        comment: String,
        date: Option<i32>,
        price: Option<Price>,
    },
    PostPaid(Price),
    PostRefunded {
        by_payer: bool,
    },
    SuggestedBirthday {
        day: i32,
        month: i32,
        year: Option<i32>,
    },
    NewCreator {
        user: i64,
        pending: bool,
    },
    NoForwards {
        was: bool,
        now: bool,
    },
    NoForwardsRequest {
        expired: bool,
    },
    PollAnswer {
        text: String,
        added: bool,
    },
    ManagedBot(i64),
    Grams {
        nanos: i64,
        address: String,
        comment: String,
        encrypted: bool,
    },
    TonConnect {
        accepted: bool,
        declined: bool,
        expires: i32,
        topic: String,
        app: String,
    },
    FreeMessagesLink,
    OnchainOffer {
        name: String,
        nanos: i64,
        buyer: bool,
        accepted: bool,
        declined: bool,
        cancelled: bool,
        cancelling: bool,
        expired: bool,
        settled: bool,
        expires: i32,
    },
    BotInvite(i64),
}

/// "Title #123" of a collectible.
fn gift_name(gift: &enums::StarGift) -> Option<String> {
    match gift {
        enums::StarGift::Unique(g) => Some(format!("{} #{}", g.title, g.num)),
        enums::StarGift::StarGift(_) => None,
    }
}

fn plain(text: &enums::TextWithEntities) -> String {
    let enums::TextWithEntities::TextWithEntities(t) = text;
    t.text.clone()
}

fn document(kind: &enums::SecureValueType) -> &'static str {
    use enums::SecureValueType as T;
    match kind {
        T::PersonalDetails => "personal details",
        T::Passport | T::DriverLicense | T::IdentityCard | T::InternalPassport => {
            "proof of identity"
        }
        T::Address => "address",
        T::UtilityBill
        | T::BankStatement
        | T::RentalAgreement
        | T::PassportRegistration
        | T::TemporaryRegistration => "proof of address",
        T::Phone => "phone number",
        T::Email => "email address",
    }
}

/// What a service message of these kinds tells.
pub fn of_action(action: &enums::MessageAction) -> Option<Action> {
    use enums::MessageAction as A;
    Some(match action {
        A::PaymentSent(a) => Action::Paid {
            cost: Price::money(a.total_amount, &a.currency),
            recurring_init: a.recurring_init,
            recurring_used: a.recurring_used,
        },
        A::PaymentSentMe(a) => Action::BotPaid {
            cost: Price::money(a.total_amount, &a.currency),
            recurring: a.recurring_used,
        },
        A::PaymentRefunded(a) => Action::Refunded {
            peer: peer_key(&a.peer),
            cost: Price::money(a.total_amount, &a.currency),
        },
        A::SecureValuesSent(a) => Action::Documents(a.types.iter().map(document).collect()),
        A::GeoProximityReached(a) => Action::Proximity {
            from: peer_key(&a.from_id),
            to: peer_key(&a.to_id),
            meters: a.distance,
        },
        A::GroupCallScheduled(a) => Action::CallScheduled {
            date: a.schedule_date,
        },
        A::SetChatTheme(a) => match &a.theme {
            enums::ChatTheme::ChatTheme(t) => Action::Theme(t.emoticon.clone()),
            enums::ChatTheme::UniqueGift(t) => Action::GiftTheme(gift_name(&t.gift)?),
        },
        A::WebViewDataSent(a) => Action::WebViewData(a.text.clone()),
        A::WebViewDataSentMe(a) => Action::WebViewData(a.text.clone()),
        A::SuggestProfilePhoto(a) => Action::SuggestedPhoto {
            photo: photo_ref(&a.photo),
            video: matches!(&a.photo, enums::Photo::Photo(p)
                if p.video_sizes.as_ref().is_some_and(|v| !v.is_empty())),
        },
        A::RequestedPeer(a) => Action::SharedPeers(a.peers.iter().map(peer_key).collect()),
        A::RequestedPeerSentMe(a) => Action::SharedPeers(
            (a.peers.iter())
                .map(|p| match p {
                    enums::RequestedPeer::User(p) => PeerKey::user(p.user_id),
                    enums::RequestedPeer::Chat(p) => PeerKey::chat(p.chat_id),
                    enums::RequestedPeer::Channel(p) => PeerKey::channel(p.channel_id),
                })
                .collect(),
        ),
        A::SetChatWallPaper(a) => Action::Wallpaper {
            same: a.same,
            both: a.for_both,
            id: match &a.wallpaper {
                enums::WallPaper::WallPaper(w) => w.id,
                enums::WallPaper::NoFile(w) => w.id,
            },
        },
        A::GiveawayLaunch(a) => Action::GiveawayLaunch {
            stars: a.stars.unwrap_or(0),
        },
        A::GiveawayResults(a) => Action::GiveawayResults {
            stars: a.stars,
            winners: a.winners_count,
            unclaimed: a.unclaimed_count,
        },
        A::PaidMessagesRefunded(a) => Action::MessagesRefunded { stars: a.stars },
        A::PaidMessagesPrice(a) => Action::MessagesPrice {
            stars: a.stars,
            broadcast: a.broadcast_messages_allowed,
        },
        A::TodoCompletions(a) => Action::TodoDone {
            completed: a.completed.clone(),
            incompleted: a.incompleted.clone(),
        },
        A::TodoAppendTasks(a) => Action::TodoAppended(
            (a.list.iter())
                .map(|t| {
                    let enums::TodoItem::TodoItem(t) = t;
                    plain(&t.title)
                })
                .collect(),
        ),
        A::SuggestedPostApproval(a) => Action::PostDecision {
            rejected: a.rejected,
            too_low: a.balance_too_low,
            comment: a.reject_comment.clone().unwrap_or_default(),
            date: a.schedule_date,
            price: a.price.as_ref().map(Price::of),
        },
        A::SuggestedPostSuccess(a) => Action::PostPaid(Price::of(&a.price)),
        A::SuggestedPostRefund(a) => Action::PostRefunded {
            by_payer: a.payer_initiated,
        },
        A::SuggestBirthday(a) => {
            let enums::Birthday::Birthday(b) = &a.birthday;
            Action::SuggestedBirthday {
                day: b.day,
                month: b.month,
                year: b.year,
            }
        }
        A::NewCreatorPending(a) => Action::NewCreator {
            user: a.new_creator_id,
            pending: true,
        },
        A::ChangeCreator(a) => Action::NewCreator {
            user: a.new_creator_id,
            pending: false,
        },
        A::NoForwardsToggle(a) => Action::NoForwards {
            was: a.prev_value,
            now: a.new_value,
        },
        A::NoForwardsRequest(a) => Action::NoForwardsRequest { expired: a.expired },
        A::PollAppendAnswer(a) => Action::PollAnswer {
            text: answer(&a.answer),
            added: true,
        },
        A::PollDeleteAnswer(a) => Action::PollAnswer {
            text: answer(&a.answer),
            added: false,
        },
        A::ManagedBotCreated(a) => Action::ManagedBot(a.bot_id),
        A::GramTransfer(a) => Action::Grams {
            nanos: a.amount,
            address: a.peer_address.clone(),
            comment: a.comment.clone().unwrap_or_default(),
            encrypted: a.comment_encrypted,
        },
        A::WalletTonConnectRequest(a) => Action::TonConnect {
            accepted: a.accepted,
            declined: a.declined,
            expires: a.expires,
            topic: a.topic.clone().unwrap_or_default(),
            app: a.dapp_name.clone().unwrap_or_default(),
        },
        A::NoPaidMessagesTokenUsed => Action::FreeMessagesLink,
        A::StarGiftOnchainOffer(a) => Action::OnchainOffer {
            name: gift_name(&a.gift)?,
            nanos: a.amount,
            buyer: a.buyer,
            accepted: a.accepted,
            declined: a.declined,
            cancelled: a.cancelled,
            cancelling: a.cancelling,
            expired: a.expired,
            settled: a.settled,
            expires: a.expires_at,
        },
        A::BotInvite(a) => Action::BotInvite(a.inviter_id),
        _ => return None,
    })
}

fn answer(a: &enums::PollAnswer) -> String {
    match a {
        enums::PollAnswer::PollAnswer(a) => plain(&a.text),
        enums::PollAnswer::InputPollAnswer(a) => plain(&a.text),
    }
}
