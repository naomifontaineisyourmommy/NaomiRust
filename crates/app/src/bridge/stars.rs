//! Stars and affiliate programs between the server and the window: asked for on the
//! profiles' thread ([`super::profile::reader`]), nothing of it is cached.

use tdr_api::Client;
use tdr_data::star_ref::{self, Joined, Program, Programs, Sort};
use tdr_data::stars::{self, Amount, Entry, Flow, Other, Package, Stats, Status, Subscription};
use tdr_data::tdr_storage::{PeerKey, PeerRow, Storage};
use tdr_data::tdr_tl::enums::InputPeer;
use tdr_data::{describe, profile};
use tokio::sync::mpsc;
use tracing::debug;

use super::{ChatKind, DialogItem, Update};

#[derive(Debug, Clone)]
pub enum Request {
    /// The balance and the subscriptions.
    Status,
    /// The first page of the history, or the one after `offset`.
    History {
        flow: Flow,
        offset: Option<String>,
    },
    Subscriptions(String),
    /// What Stars cost for us, or as a gift.
    Packages(Option<PeerKey>),
    Stats {
        dark: bool,
    },
    /// People to give Stars to.
    Frequent,
    /// Mini apps Stars are spent in ("See Examples").
    Examples,
    Programs {
        sort: Sort,
        offset: Option<String>,
    },
    /// The programs joined already.
    Joined,
    /// Who the commissions may go to.
    Recipients,
    /// Is there a link of `to` for this bot.
    Link {
        bot: PeerKey,
        to: PeerKey,
    },
    Connect {
        bot: PeerKey,
        to: PeerKey,
    },
    Revoke(String),
}

#[derive(Debug)]
pub enum Got {
    Status(Option<Status>),
    History(Flow, Option<String>, Option<Status>),
    Subscriptions(Option<Status>),
    Packages(Option<PeerKey>, Vec<Package>),
    Stats(Option<Stats>),
    Frequent(Vec<PeerRow>, Vec<PeerRow>),
    Examples(Vec<PeerRow>),
    Programs(Sort, bool, Option<Programs>),
    Joined(Vec<Joined>, Vec<PeerRow>),
    Recipients(Vec<PeerRow>),
    Link(PeerKey, PeerKey, Option<Joined>),
    Connected(PeerKey, PeerKey, Result<Joined, String>),
    Revoked(String, bool),
}

#[derive(Debug, Clone)]
pub enum Answer {
    Balance(Amount),
    History {
        flow: Flow,
        more: bool,
        list: Vec<Entry>,
        next: Option<String>,
    },
    Subscriptions {
        more: bool,
        list: Vec<Subscription>,
        next: Option<String>,
    },
    Packages(Option<PeerKey>, Vec<Package>),
    /// `None`: they did not load.
    Stats(Option<Box<Stats>>),
    /// Those written to most and all the contacts.
    Frequent(Vec<DialogItem>, Vec<DialogItem>),
    Examples(Vec<DialogItem>),
    Programs {
        sort: Sort,
        more: bool,
        list: Vec<Program>,
        next: Option<String>,
    },
    Joined(Vec<Joined>),
    Recipients(Vec<DialogItem>),
    Link(PeerKey, PeerKey, Option<Joined>),
    Connected(PeerKey, PeerKey, Result<Joined, String>),
    Revoked(String, bool),
}

fn or_log<T>(what: &'static str, result: tdr_data::Result<T>) -> Option<T> {
    result.map_err(|e| debug!("stars {what}: {e}")).ok()
}

/// The request as something to wait for; the cache is read at once.
pub fn run(
    request: Request,
    store: &Storage,
    client: Client,
) -> impl std::future::Future<Output = Option<Got>> + Send + 'static {
    let bot = match &request {
        Request::Link { bot, .. } | Request::Connect { bot, .. } => Some(*bot),
        Request::Packages(bot) => *bot,
        _ => None,
    };
    let bot = bot.and_then(|bot| profile::input_user_in(store, bot));
    let to = match &request {
        Request::Link { to, .. } | Request::Connect { to, .. } => profile::input_peer(store, *to),
        _ => None,
    };
    async move {
        let me = InputPeer::InputPeerSelf;
        Some(match request {
            Request::Status => Got::Status(or_log("status", stars::load(&client).await)),
            Request::History { flow, offset } => {
                let from = offset.clone().unwrap_or_default();
                let found = stars::history(&client, flow, &from).await;
                Got::History(flow, offset, or_log("history", found))
            }
            Request::Subscriptions(offset) => {
                let found = stars::subscriptions(&client, &offset).await;
                Got::Subscriptions(or_log("subscriptions", found))
            }
            Request::Packages(gift) => {
                if gift.is_some() && bot.is_none() {
                    return None;
                }
                let found = stars::packages(&client, bot).await;
                Got::Packages(gift, or_log("packages", found)?)
            }
            Request::Stats { dark } => {
                Got::Stats(or_log("stats", stars::stats(&client, dark).await))
            }
            Request::Frequent => {
                let (top, all) = tokio::join!(
                    stars::frequent(&client),
                    tdr_data::search::contacts(&client)
                );
                let fit = |rows: Option<Vec<PeerRow>>| {
                    let rows = rows.unwrap_or_default().into_iter();
                    rows.filter(may_get).collect()
                };
                Got::Frequent(fit(or_log("frequent", top)), fit(or_log("contacts", all)))
            }
            Request::Examples => {
                // Only the first page, as in the original.
                let found = tdr_data::search::popular_apps(&client, String::new()).await;
                Got::Examples(or_log("examples", found).unwrap_or_default().0)
            }
            Request::Programs { sort, offset } => {
                let from = offset.clone().unwrap_or_default();
                let found = star_ref::suggested(&client, me, sort, &from).await;
                Got::Programs(sort, offset.is_some(), or_log("programs", found))
            }
            Request::Joined => {
                let (list, users) = or_log("joined", star_ref::connected(&client, me).await)?;
                Got::Joined(list, users)
            }
            Request::Recipients => {
                let found = or_log("recipients", star_ref::recipients(&client).await);
                Got::Recipients(found.unwrap_or_default())
            }
            Request::Link { bot: id, to: peer } => {
                let found = star_ref::connected_one(&client, to?, bot?).await;
                let found = or_log("link", found).flatten();
                Got::Link(id, peer, found.filter(|j| !j.revoked))
            }
            Request::Connect { bot: id, to: peer } => {
                let result = match star_ref::connect(&client, to?, bot?).await {
                    Ok(Some(joined)) => Ok(joined),
                    Ok(None) => Err("EMPTY".into()),
                    Err(e) => Err(e.to_string()),
                };
                Got::Connected(id, peer, result)
            }
            Request::Revoke(link) => {
                let done = star_ref::revoke(&client, me, &link).await;
                Got::Revoked(link, or_log("revoke", done).is_some())
            }
        })
    }
}

/// What the window is told, and the chats named there, in `know`'s hands first.
pub fn answers(got: Got, mut know: impl FnMut(Vec<PeerRow>) -> Vec<DialogItem>) -> Vec<Answer> {
    let mut page = |status: Option<Status>| {
        let mut status = status.unwrap_or_default();
        status.docs.iter().for_each(super::know_document);
        know(std::mem::take(&mut status.peers));
        status
    };
    match got {
        Got::Status(None) => Vec::new(),
        Got::Status(Some(status)) => {
            let status = page(Some(status));
            vec![
                Answer::Balance(status.balance),
                Answer::Subscriptions {
                    more: false,
                    list: status.subscriptions,
                    next: status.subscriptions_next,
                },
            ]
        }
        Got::History(flow, offset, found) => {
            let failed = found.is_none();
            let status = page(found);
            let mut out = vec![Answer::History {
                flow,
                more: offset.is_some(),
                list: status.history,
                next: status.next.filter(|n| offset.as_ref() != Some(n)),
            }];
            if !failed {
                out.push(Answer::Balance(status.balance));
            }
            out
        }
        Got::Subscriptions(found) => {
            let status = page(found);
            vec![Answer::Subscriptions {
                more: true,
                list: status.subscriptions,
                next: status.subscriptions_next,
            }]
        }
        Got::Packages(gift, list) => vec![Answer::Packages(gift, list)],
        Got::Stats(stats) => vec![Answer::Stats(stats.map(Box::new))],
        Got::Frequent(top, contacts) => {
            let (top, mut contacts) = (know(top), know(contacts));
            contacts.sort_by_cached_key(|d| d.name.to_lowercase());
            vec![Answer::Frequent(top, contacts)]
        }
        Got::Examples(rows) => {
            let names: Vec<_> = (rows.iter())
                .filter(|r| describe::peer_info(r).active_users.is_none_or(|n| n <= 0))
                .filter_map(|r| Some((r.key, describe::username(r)?)))
                .collect();
            let mut list = know(rows);
            // A bot without known users is told by its username.
            for d in &mut list {
                if let Some((_, name)) = names.iter().find(|(key, _)| *key == d.peer) {
                    d.status = format!("@{name}");
                }
            }
            vec![Answer::Examples(list)]
        }
        Got::Programs(sort, more, found) => {
            let found = found.unwrap_or_default();
            know(found.users);
            vec![Answer::Programs {
                sort,
                more,
                list: found.list,
                next: found.next,
            }]
        }
        Got::Joined(list, rows) => {
            know(rows);
            vec![Answer::Joined(list)]
        }
        Got::Recipients(rows) => vec![Answer::Recipients(know(rows))],
        Got::Link(bot, to, joined) => vec![Answer::Link(bot, to, joined)],
        Got::Connected(bot, to, result) => vec![Answer::Connected(bot, to, result)],
        Got::Revoked(link, ok) => vec![Answer::Revoked(link, ok)],
    }
}

/// Who may be given Stars: not us, not bots, not Telegram itself.
pub fn may_get(row: &PeerRow) -> bool {
    let info = describe::peer_info(row);
    info.kind == ChatKind::User && !info.deleted && row.key.id != tdr_data::SERVICE_NOTIFICATIONS_ID
}

// ----- The demo -----

const DEMO_LINK: &str = "https://t.me/demobot?start=_tgr_AbCdEf123456";

fn demo_program(bot: PeerKey, i: i32) -> Program {
    Program {
        bot,
        commission: [800, 500, 305, 100][i as usize % 4],
        months: [12, 0, 1, 36][i as usize % 4],
        daily: (i % 2 == 0).then_some(Amount {
            whole: 0,
            nanos: 30_000_000,
            ton: false,
        }),
    }
}

pub fn demo_star_ref(bot: PeerKey) -> Program {
    demo_program(bot, 0)
}

/// One transaction of every kind.
fn demo_history(chats: &[DialogItem]) -> Vec<Entry> {
    let of = |kind: ChatKind, n: usize| {
        let found = chats.iter().filter(|d| d.kind == kind && !d.is_saved);
        Other::Peer(found.cycle().nth(n).map_or(PeerKey::user(1), |d| d.peer))
    };
    let (alice, mom) = (of(ChatKind::User, 0), of(ChatKind::User, 1));
    let (bot, channel) = (of(ChatKind::Bot, 0), of(ChatKind::Channel, 0));
    let key = |other| match other {
        Other::Peer(peer) => Some(peer),
        _ => None,
    };
    let gifts = super::gifts::demo_gifts(PeerKey::user(1), Default::default());
    let plain = gifts.iter().find(|g| g.unique.is_none()).cloned();
    let unique = gifts.iter().find(|g| g.unique.is_some()).cloned();
    let now = chrono::Utc::now().timestamp() as i32;
    let mut out: Vec<Entry> = Vec::new();
    let mut add = |stars: i64, other: Other, set: &dyn Fn(&mut Entry)| {
        let n = out.len() as i32;
        let id = format!("stxDemo{n:02}kQ7ZpR4vW9mXyT2cLbN8sGfHj");
        let mut e = Entry::new(&id, now - 3600 - n * 40_000, Amount::stars(stars), other);
        set(&mut e);
        out.push(e);
    };
    let gift = |e: &mut Entry, g: &Option<tdr_data::gifts::Gift>| {
        e.gift = g.clone().map(Box::new);
        e.gifted = true;
    };
    add(-50, alice, &|e| gift(e, &plain));
    add(43, alice, &|e| {
        gift(e, &plain);
        e.converts_to = 43;
    });
    add(-999, alice, &|e| {
        gift(e, &unique);
        e.resale = true;
    });
    add(800, mom, &|e| {
        gift(e, &unique);
        e.resale = true;
        e.commission = 200;
    });
    add(-25, mom, &|e| gift(e, &unique));
    add(-100, Other::Fragment, &|e| {
        gift(e, &unique);
        e.upgraded = true;
    });
    add(-200, alice, &|e| {
        gift(e, &unique);
        e.offer = true;
    });
    add(-18, channel, &|e| {
        e.reaction = true;
        e.message = Some(3);
    });
    add(500, Other::Fragment, &|_| {});
    add(1000, Other::PremiumBot, &|_| {});
    add(250, Other::AppStore, &|_| {});
    add(350, Other::PlayMarket, &|e| e.pending = true);
    add(150, Other::Fragment, &|e| e.gifted = true);
    add(75, alice, &|e| e.gifted = true);
    add(-120, bot, &|e| {
        e.title = "Umbrella Pack".into();
        e.description = "Ten umbrellas for your rainy days in the demo.".into();
    });
    add(120, bot, &|e| {
        e.title = "Umbrella Pack".into();
        e.refunded = true;
    });
    add(-60, Other::Ads, &|e| e.failed = true);
    add(-5, Other::Api, &|e| e.flood_skip = 1200);
    add(-10, channel, &|e| e.posts_search = true);
    add(-30, channel, &|e| e.subscription = 30 * 86_400);
    add(-40, bot, &|e| {
        e.subscription = 30 * 86_400;
        e.title = "Weather Pro".into();
    });
    add(500, channel, &|e| e.giveaway = Some(5));
    add(-1000, alice, &|e| {
        e.premium_months = 3;
        e.gifted = true;
    });
    add(-3, alice, &|e| e.paid_messages = 3);
    add(8, alice, &|e| {
        e.paid_messages = 2;
        e.paid_rest = Some(Amount::stars(2));
        e.paid_commission = 150;
        e.actor = key(e.other);
    });
    add(12, bot, &|e| e.commission = 305);
    add(70, bot, &|e| {
        e.commission = 300;
        e.commission_amount = Some(Amount::stars(30));
        e.affiliate = key(alice);
    });
    add(-7, channel, &|e| e.live = true);
    add(-1, Other::Unsupported, &|_| {});
    out
}

fn demo_subscriptions(chats: &[DialogItem]) -> Vec<Subscription> {
    let now = chrono::Utc::now().timestamp() as i32;
    let of = |kind: ChatKind| chats.iter().find(|d| d.kind == kind).map(|d| d.peer);
    let one = |peer: Option<PeerKey>, title: &str, days: i32, canceled: (bool, bool)| {
        Some(Subscription {
            id: format!("sub{title}{days}"),
            peer: peer?,
            until: now + days * 86_400,
            period: 30 * 86_400,
            stars: 40,
            title: title.into(),
            photo: None,
            canceled: canceled.0 || canceled.1,
            canceled_by_bot: canceled.1,
            can_join_again: false,
            invite: None,
            invoice: None,
        })
    };
    let (bot, channel) = (of(ChatKind::Bot), of(ChatKind::Channel));
    [
        one(channel, "", 12, (false, false)),
        one(bot, "Weather Pro", 5, (true, false)),
        one(bot, "Radar", 3, (false, true)),
        one(channel, "", -4, (false, false)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn demo_packages() -> Vec<Package> {
    let list = [
        (50, 99, true),
        (75, 149, true),
        (100, 199, false),
        (150, 299, true),
        (250, 499, false),
        (350, 699, true),
        (500, 999, false),
        (750, 1499, true),
        (1000, 1999, false),
        (1500, 2999, true),
        (2500, 4999, false),
        (5000, 9999, true),
        (10_000, 19_999, false),
        (25_000, 49_999, true),
        (50_000, 99_999, false),
        (150_000, 299_999, false),
    ];
    (list.into_iter())
        .map(|(stars, amount, extended)| Package {
            stars,
            currency: "USD".into(),
            amount,
            extended,
        })
        .collect()
}

fn demo_stats() -> Stats {
    let day = 86_400_000i64;
    let today = chrono::Utc::now().timestamp_millis() / day * day;
    let days = 60i64;
    let dates: Vec<String> = (0..days)
        .map(|i| (today - (days - 1 - i) * day).to_string())
        .collect();
    let values: Vec<String> = (0..days)
        .map(|i| match i * 37 % 11 {
            0..=6 => "0".into(),
            k => (k * 7 + i % 5 * 9).to_string(),
        })
        .collect();
    let graph = format!(
        r##"{{"columns":[["x",{}],["y0",{}]],"types":{{"y0":"bar","x":"x"}},"names":{{"y0":"Revenue"}},"colors":{{"y0":"GOLDEN#eba52d"}},"yTickFormatter":"XTR"}}"##,
        dates.join(","),
        values.join(",")
    );
    Stats {
        graph: Some(graph),
        current: Amount::stars(1_217),
        available: Amount::stars(943),
        overall: Amount::stars(5_420),
        rate: 0.013,
        withdrawal: false,
    }
}

pub(super) fn demo(request: Request, chats: &[DialogItem], tx: &mpsc::UnboundedSender<Update>) {
    let send = |answer| {
        let _ = tx.send(Update::Profile(super::profile::Answer::Stars(answer)));
    };
    let bots = || chats.iter().filter(|d| d.kind == ChatKind::Bot);
    let joined = |bot| Joined {
        program: demo_program(bot, 1),
        link: DEMO_LINK.into(),
        date: 1_700_000_000,
        users: 24,
        revoked: false,
    };
    match request {
        Request::Status => {
            send(Answer::Balance(Amount::stars(1_217)));
            send(Answer::Subscriptions {
                more: false,
                list: demo_subscriptions(chats),
                next: None,
            });
        }
        Request::History { flow, offset } => {
            let mut list = demo_history(chats);
            list.retain(|e| match flow {
                Flow::All => true,
                Flow::Incoming => e.incoming,
                Flow::Outgoing => !e.incoming,
            });
            send(Answer::History {
                flow,
                more: offset.is_some(),
                list,
                next: None,
            });
        }
        Request::Subscriptions(_) => {}
        Request::Packages(gift) => send(Answer::Packages(gift, demo_packages())),
        Request::Stats { .. } => send(Answer::Stats(Some(Box::new(demo_stats())))),
        Request::Frequent => {
            let people: Vec<_> = (chats.iter())
                .filter(|d| d.kind == ChatKind::User && !d.is_saved)
                .cloned()
                .collect();
            send(Answer::Frequent(
                people.iter().take(3).cloned().collect(),
                people,
            ));
        }
        Request::Examples => {
            let list = (0..).zip(bots().cycle().take(bots().count() * 12));
            send(Answer::Examples(
                list.map(|(i, d)| DialogItem {
                    status: if i % 5 == 3 {
                        "@demo_bot".into()
                    } else {
                        crate::present::count_text(
                            12_000 + i * 7_313,
                            "monthly user",
                            "monthly users",
                        )
                    },
                    ..d.clone()
                })
                .collect(),
            ));
        }
        Request::Programs { sort, .. } => {
            let mut list: Vec<Program> = (0..)
                .zip(bots().cycle().take(bots().count() * 4))
                .map(|(i, d)| demo_program(d.peer, i))
                .collect();
            if sort != Sort::Profitability {
                list.reverse();
            }
            send(Answer::Programs {
                sort,
                more: false,
                list,
                next: None,
            });
        }
        Request::Joined => send(Answer::Joined(
            bots().skip(1).take(1).map(|d| joined(d.peer)).collect(),
        )),
        Request::Recipients => {
            // The demo's accounts are 103 and up.
            let me = (chats.iter().find(|d| d.is_saved)).map(|d| DialogItem {
                peer: PeerKey::user(103),
                ..d.clone()
            });
            let known = super::profile::Answer::Known(me.into_iter().collect());
            let _ = tx.send(Update::Profile(known));
            let mine = chats.iter().filter(|d| d.kind == ChatKind::Channel);
            send(Answer::Recipients(mine.take(2).cloned().collect()));
        }
        Request::Link { bot, to } => send(Answer::Link(bot, to, None)),
        Request::Connect { bot, to } => send(Answer::Connected(bot, to, Ok(joined(bot)))),
        Request::Revoke(link) => send(Answer::Revoked(link, true)),
    }
}
