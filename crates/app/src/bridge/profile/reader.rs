//! The profiles' own thread: it reads the cache through its own connection and asks
//! the server by itself, so that a profile opens at once while the data loop is busy
//! with the chat behind it. What must be kept goes to the loop as [`Request::Got`].

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use tdr_api::Client;
use tdr_data::gifts::{self, GiftsFilter};
use tdr_data::profile::{self, MembersOf};
use tdr_data::tdr_storage::{PeerKey, PeerKind, PeerRow, Storage};
use tdr_data::tdr_tl::{enums, functions};
use tdr_data::{convert, describe};
use tokio::sync::mpsc;

use super::{Answer, Got, ProfileKey, Request, by_name, cached_members, migrated_from, or_log};
use crate::bridge::{ChatKind, Command, Context, DialogItem, Update};

/// The account's connection, once there is one.
pub type Server = Arc<OnceLock<(Client, tokio::runtime::Handle)>>;

/// How long a request waits for the connection when the app has just started.
const WAIT_SERVER: Duration = Duration::from_secs(10);

pub enum Job {
    Ask(Request, Sender<Job>),
    /// The chat was opened: its profile may be next.
    Preload(PeerKey, Sender<Job>),
    Came(Got, Sender<Job>),
}

/// Is a request answered here; the rest is the data loop's.
pub fn takes(request: &Request) -> bool {
    matches!(
        request,
        Request::Open(_)
            | Request::Gifts { .. }
            | Request::Posts { .. }
            | Request::Albums(..)
            | Request::Traits(_)
            | Request::QrBackdrops
            | Request::Value(_)
            | Request::Gift(_)
            | Request::SavedGift { .. }
            | Request::Sublists
            | Request::Photos(_)
            | Request::Common(_)
            | Request::Voters { .. }
            | Request::Know(_)
            | Request::Collections(_)
            | Request::Music { .. }
            | Request::Bought(_)
            | Request::TonConfig
            | Request::Stars(_)
            | Request::MediaView(_)
    )
}

pub fn start(
    path: PathBuf,
    server: Server,
    commands: mpsc::UnboundedSender<Command>,
    tx: mpsc::UnboundedSender<Update>,
) -> Sender<Job> {
    let (job_tx, job_rx) = std::sync::mpsc::channel::<Job>();
    std::thread::Builder::new()
        .name("profiles".into())
        .spawn(move || {
            let mut reader = Reader {
                store: None,
                server,
                commands,
                tx,
                gifts: HashMap::new(),
                posts: HashMap::new(),
                preloaded: HashSet::new(),
                colors_asked: false,
                zones_asked: false,
            };
            while let Ok(job) = job_rx.recv() {
                if reader.store.is_none() {
                    reader.store = Storage::open_reader(&path).ok();
                }
                let Some(store) = reader.store.take() else {
                    continue;
                };
                match job {
                    Job::Ask(request, back) => reader.ask(&store, request, &back),
                    Job::Preload(peer, back) => reader.preload(&store, peer, &back),
                    Job::Came(got, back) => reader.came(&store, got, &back),
                }
                reader.store = Some(store);
            }
        })
        .expect("spawn profiles");
    job_tx
}

struct Reader {
    store: Option<Storage>,
    server: Server,
    commands: mpsc::UnboundedSender<Command>,
    tx: mpsc::UnboundedSender<Update>,
    /// Where the next page of the gifts, of the stories begins.
    gifts: HashMap<(PeerKey, GiftsFilter), String>,
    posts: HashMap<(PeerKey, gifts::PostsOf), i32>,
    /// Whose full info was asked for in this run.
    preloaded: HashSet<PeerKey>,
    colors_asked: bool,
    zones_asked: bool,
}

/// A chat as the server has just named it (the cache may not have it yet).
fn item_of(store: &Storage, ctx: &Context, row: &PeerRow) -> DialogItem {
    let mut view = crate::bridge::community::empty_view(row.key, row.clone());
    view.dialog.mute_until = store.own_mute(row.key).ok().flatten();
    crate::bridge::dialog_item(store, &view, ctx)
}

fn items_of(store: &Storage, rows: &[PeerRow]) -> Vec<DialogItem> {
    let ctx = Context::load(store);
    rows.iter().map(|r| item_of(store, &ctx, r)).collect()
}

impl Reader {
    fn answer(&self, answer: Answer) {
        let _ = self.tx.send(Update::Profile(answer));
    }

    fn keep(&self, got: Got) {
        let got = Request::Got(Arc::new(got));
        let _ = self.commands.send(Command::Profile(got));
    }

    fn client(&self) -> Option<Client> {
        let since = Instant::now();
        while self.server.get().is_none() && since.elapsed() < WAIT_SERVER {
            std::thread::sleep(Duration::from_millis(50));
        }
        self.server.get().map(|(client, _)| client.clone())
    }

    /// Runs a request; its answer comes back as a job.
    fn spawn(
        &self,
        back: &Sender<Job>,
        job: impl std::future::Future<Output = Option<Got>> + Send + 'static,
    ) {
        let Some((_, handle)) = self.server.get() else {
            return;
        };
        let back = back.clone();
        handle.spawn(async move {
            if let Some(got) = job.await {
                let again = back.clone();
                let _ = back.send(Job::Came(got, again));
            }
        });
    }

    fn ask(&mut self, store: &Storage, request: Request, back: &Sender<Job>) {
        if let Request::Open(key) = request {
            self.open(store, key, back);
            return;
        }
        let Some(client) = self.client() else { return };
        match request {
            Request::Gifts { peer, filter, more } => {
                let offset = match self.gifts.remove(&(peer, filter)) {
                    Some(next) if more => next,
                    None if more => return,
                    _ => String::new(),
                };
                if let Some(input) = profile::input_peer(store, peer) {
                    self.spawn(back, async move {
                        let found = gifts::saved(&client, input, filter, &offset).await;
                        Some(Got::Gifts {
                            peer,
                            filter,
                            more,
                            found: or_log("gifts", found),
                        })
                    });
                }
            }
            Request::Albums(peer) => {
                if let Some(input) = profile::input_peer(store, peer) {
                    self.spawn(back, async move {
                        let found = gifts::albums(&client, input).await;
                        Some(Got::Albums(peer, or_log("albums", found)?))
                    });
                }
            }
            Request::Posts { peer, of, more } => {
                let after = match self.posts.remove(&(peer, of)) {
                    Some(next) if more => next,
                    None if more => return,
                    _ => 0,
                };
                if let Some(input) = profile::input_peer(store, peer) {
                    self.spawn(back, async move {
                        let found = gifts::posts(&client, input, of, after).await;
                        Some(Got::Posts {
                            peer,
                            of,
                            more,
                            found: or_log("posts", found),
                        })
                    });
                }
            }
            Request::Collections(peer) => {
                if let Some(input) = profile::input_peer(store, peer) {
                    self.spawn(back, async move {
                        let found = gifts::collections(&client, input).await;
                        let (list, docs) = or_log("collections", found)?;
                        Some(Got::Collections(peer, list, docs))
                    });
                }
            }
            Request::Music { peer, offset } => {
                if let Some(user) = profile::input_user_in(store, peer) {
                    self.spawn(back, async move {
                        let found = profile::music(&client, user, offset).await;
                        let (list, total) = or_log("music", found).unwrap_or_default();
                        Some(Got::Music {
                            peer,
                            offset,
                            list,
                            total,
                        })
                    });
                }
            }
            Request::Bought(item) => self.spawn(back, async move {
                let found = profile::bought_info(&client, &item).await;
                Some(Got::Bought(item, or_log("bought", found)))
            }),
            Request::TonConfig => self.spawn(back, async move {
                or_log("ton config", profile::ton_config(&client).await).map(Got::TonConfig)
            }),
            Request::Stars(request) => {
                let job = crate::bridge::stars::run(request, store, client);
                self.spawn(back, async move { job.await.map(Got::Stars) });
            }
            Request::MediaView(request) => {
                let job = crate::bridge::media_view::run(request, store, client);
                self.spawn(back, async move { job.await.map(Got::MediaView) });
            }
            Request::QrBackdrops => self.spawn(back, async move {
                let found = profile::share_backdrops(&client).await;
                Some(Got::QrBackdrops(or_log("qr backdrops", found)?))
            }),
            Request::Traits(kind) => self.spawn(back, async move {
                let found = gifts::traits(&client, kind).await;
                let (traits, docs) = or_log("gift traits", found)?;
                Some(Got::Traits(kind, traits, docs))
            }),
            Request::Sublists => self.spawn(back, async move {
                or_log("sublists", tdr_data::saved::sublists(&client).await).map(Got::Sublists)
            }),
            Request::SavedGift { key, saved, slug } => {
                let input = saved.input(|peer| profile::input_peer(store, peer));
                self.spawn(back, async move {
                    let mut found = None;
                    if let Some(input) = input {
                        let list = tdr_data::gift_message::saved(&client, input).await;
                        // `MatchesCollectibleReceipt`: it may be another one by now.
                        found = or_log("saved gift", list).filter(|f| {
                            f.gifts.last().is_some_and(|g| {
                                let own = g.unique.as_ref().map(|u| &u.slug);
                                slug.is_none() || own == slug.as_ref()
                            })
                        });
                    }
                    if let Some(slug) = slug.filter(|_| found.is_none()) {
                        found = or_log("gift", gifts::by_slug(&client, &slug).await);
                    }
                    Some(Got::Gift(key, found))
                });
            }
            Request::Gift(slug) => self.spawn(back, async move {
                let found = gifts::by_slug(&client, &slug).await;
                Some(Got::Gift(slug, or_log("gift", found)))
            }),
            Request::Value(slug) => self.spawn(back, async move {
                let found = gifts::value(&client, &slug).await;
                Some(Got::Value(slug, or_log("gift value", found)))
            }),
            Request::Photos(peer) => {
                if let Some(user) = profile::input_user_in(store, peer) {
                    self.spawn(back, async move {
                        let found = profile::photos(&client, user).await;
                        Some(Got::Photos(peer, or_log("photos", found)?))
                    });
                }
            }
            Request::Know(peers) => {
                let rows: Vec<PeerRow> = (peers.iter())
                    .filter_map(|p| store.peer(*p).ok().flatten())
                    .collect();
                self.answer(Answer::Known(items_of(store, &rows)));
            }
            Request::Voters {
                peer,
                id,
                option,
                offset,
            } => {
                if let Some(input) = profile::input_peer(store, peer) {
                    self.spawn(back, async move {
                        use tdr_data::polls::voters;
                        let more = offset.is_some();
                        let found = voters(&client, input, id, &option, offset).await;
                        // Nothing: the page doesn't wait for them any more.
                        let found = or_log("voters", found).unwrap_or_default();
                        let of = (peer, id, option);
                        Some(Got::Voters { of, more, found })
                    });
                }
            }
            Request::Common(peer) => {
                if let Some(user) = profile::input_user_in(store, peer) {
                    self.spawn(back, common(client, user, peer));
                }
            }
            _ => {}
        }
    }

    /// `peer->updateFull()` of an opened chat: once in a run.
    fn preload(&mut self, store: &Storage, peer: PeerKey, back: &Sender<Job>) {
        if peer.kind == PeerKind::User && self.preloaded.insert(peer) {
            self.ask_full(store, peer, back);
        }
    }

    fn ask_full(&self, store: &Storage, peer: PeerKey, back: &Sender<Job>) {
        let Some(client) = self.client() else { return };
        match peer.kind {
            PeerKind::User => {
                if let Some(user) = profile::input_user_in(store, peer) {
                    self.spawn(back, async move {
                        let full = profile::full_user(&client, user).await;
                        Some(Got::User(peer, or_log("user", full)?))
                    });
                }
            }
            PeerKind::Channel => {
                if let Some(channel) = profile::input_channel(store, peer) {
                    self.spawn(back, async move {
                        let request = functions::channels::GetFullChannel { channel };
                        let full = client.invoke(&request).await.map_err(Into::into);
                        Some(Got::Chat(peer, or_log("channel", full)?))
                    });
                }
            }
            PeerKind::Chat => {
                let request = functions::messages::GetFullChat { chat_id: peer.id };
                self.spawn(back, async move {
                    let full = client.invoke(&request).await.map_err(Into::into);
                    Some(Got::Chat(peer, or_log("group", full)?))
                });
            }
        }
    }

    /// What is cached at once, then everything the profile shows, all together.
    fn open(&mut self, store: &Storage, key: ProfileKey, back: &Sender<Job>) {
        let peer = key.peer;
        if let Some(view) = super::view(store, key) {
            self.answer(Answer::View(Box::new(view)));
        }
        let row = store.peer(peer).ok().flatten();
        let info = row.as_ref().map(describe::peer_info).unwrap_or_default();
        let group = peer.kind == PeerKind::Chat || info.kind == ChatKind::Group;
        let whole = key.topic.is_none();
        if group
            && whole
            && let Some(members) = cached_members(store, peer)
        {
            self.answer(members);
        }
        let Some(client) = self.client() else { return };
        if whole {
            self.preloaded.insert(peer);
            self.ask_full(store, peer, back);
        }
        if let Some(input) = profile::input_peer(store, peer) {
            // What was shared, with the basic group's before the upgrade.
            let old = migrated_from(store, peer)
                .filter(|_| whole)
                .and_then(|p| profile::input_peer(store, p));
            let (client, from) = (client.clone(), input.clone());
            self.spawn(back, async move {
                let saved = async {
                    match whole {
                        true => profile::saved_from(&client, from, "", 0).await.ok(),
                        false => None,
                    }
                };
                let (counts, more, saved) = tokio::join!(
                    profile::counts(&client, input, key.topic),
                    async {
                        match old {
                            Some(old) => profile::counts(&client, old, None).await.ok(),
                            None => None,
                        }
                    },
                    saved
                );
                let mut counts = or_log("counters", counts)?;
                if let Some(more) = more {
                    counts.add(&more);
                }
                counts.saved = saved.map_or(0, |s| s.total);
                Some(Got::Counts(key, counts))
            });
        }
        if whole
            && matches!(info.kind, ChatKind::Channel | ChatKind::Bot)
            && let Some(input) = profile::input_peer(store, peer)
        {
            let client = client.clone();
            self.spawn(back, async move {
                let found = profile::similar(&client, input).await;
                let (rows, total) = or_log("similar", found)?;
                Some(Got::Similar(peer, rows, total))
            });
        }
        if group
            && whole
            && peer.kind == PeerKind::Channel
            && let Some(input) = profile::input_peer(store, peer)
        {
            let client = client.clone();
            self.spawn(back, async move {
                let of = MembersOf::Recent;
                let found = profile::members(&client, &input, &of, 0).await;
                Some(Got::Members {
                    peer,
                    of,
                    offset: 0,
                    members: or_log("members", found)?,
                })
            });
        }
        if !self.colors_asked {
            self.colors_asked = true;
            self.spawn(back, async move {
                let found = profile::colors(&client).await;
                Some(Got::Colors(or_log("colors", found)?))
            });
        }
    }

    fn came(&mut self, store: &Storage, got: Got, back: &Sender<Job>) {
        match got {
            // Shown before it is kept.
            Got::User(peer, full) => {
                let enums::users::UserFull::UserFull(f) = &full;
                let now = (f.users.iter().filter_map(convert::user_row))
                    .find(|r| r.key == peer)
                    .or_else(|| store.peer(peer).ok().flatten());
                self.show_full(store, now, convert::raw(&f.full_user));
                let info = match &f.full_user {
                    enums::UserFull::UserFull(u) => u.business_work_hours.is_some(),
                };
                if info
                    && !self.zones_asked
                    && let Some(client) = self.client()
                {
                    self.zones_asked = true;
                    self.spawn(back, async move {
                        let zones = profile::timezones(&client).await;
                        Some(Got::Zones(or_log("time zones", zones)?))
                    });
                }
                self.keep(Got::User(peer, full));
            }
            Got::Chat(peer, full) => {
                let enums::messages::ChatFull::ChatFull(f) = &full;
                let mut now = (f.chats.iter().filter_map(convert::chat_row))
                    .find(|r| r.key == peer)
                    .or_else(|| store.peer(peer).ok().flatten());
                let known = store.peer(peer).ok().flatten().and_then(|p| p.members);
                if let Some(now) = &mut now {
                    now.members = now.members.or(known);
                }
                self.show_full(store, now, convert::raw(&f.full_chat));
                self.keep(Got::Chat(peer, full));
            }
            Got::Counts(key, counts) => {
                self.answer(Answer::Counts(key, counts));
                self.keep(Got::Counts(key, counts));
            }
            Got::Similar(peer, rows, total) => {
                let list = items_of(store, &rows);
                self.answer(Answer::Similar { peer, list, total });
                self.keep(Got::Peers(rows));
            }
            Got::Voters { of, more, found } => {
                let items = items_of(store, &found.peers);
                let list = (found.list.iter())
                    .filter_map(|(peer, date)| {
                        let item = items.iter().find(|i| i.peer == *peer)?;
                        Some((by_name(store, item.clone()), *date))
                    })
                    .collect();
                self.answer(Answer::Voters {
                    of,
                    more,
                    list,
                    total: found.total,
                    next: found.next,
                });
                self.keep(Got::Peers(found.peers));
            }
            Got::Common(peer, rows) => {
                let list = items_of(store, &rows);
                self.answer(Answer::Common { peer, list });
                self.keep(Got::Peers(rows));
            }
            Got::Gifts {
                peer,
                filter,
                more,
                found,
            } => {
                let found = found.unwrap_or_default();
                found.docs.iter().for_each(crate::bridge::know_document);
                self.answer(Answer::Known(items_of(store, &found.peers)));
                self.keep(Got::Peers(found.peers));
                let next = found.next.is_some();
                if let Some(offset) = found.next {
                    self.gifts.insert((peer, filter), offset);
                }
                self.answer(Answer::Gifts {
                    peer,
                    filter,
                    more,
                    list: found.gifts,
                    total: found.total,
                    next,
                });
            }
            Got::Albums(peer, list) => self.answer(Answer::Albums(peer, list)),
            Got::Posts {
                peer,
                of,
                more,
                found,
            } => {
                let found = found.unwrap_or_default();
                if let Some(after) = found.next {
                    self.posts.insert((peer, of), after);
                }
                self.answer(Answer::Posts {
                    peer,
                    of,
                    more,
                    next: found.next.is_some(),
                    list: found.list,
                    total: found.total,
                });
            }
            Got::Collections(peer, list, docs) => {
                docs.iter().for_each(crate::bridge::know_document);
                self.answer(Answer::Collections(peer, list));
            }
            Got::Music {
                peer,
                offset,
                list,
                total,
            } => self.answer(Answer::Music {
                peer,
                offset,
                list,
                total,
            }),
            Got::Bought(item, found) => {
                let found = found.map(|(bought, rows)| {
                    self.answer(Answer::Known(items_of(store, &rows)));
                    self.keep(Got::Peers(rows));
                    Box::new(bought)
                });
                self.answer(Answer::Bought(item, found));
            }
            Got::TonConfig(config) => self.answer(Answer::TonConfig(config)),
            Got::Stars(got) => {
                if matches!(got, crate::bridge::stars::Got::Recipients(_)) {
                    // We are one of them, and our own chat may not be loaded.
                    let me = store.meta_i64("self_id").ok().flatten();
                    let row = me.and_then(|id| store.peer(PeerKey::user(id)).ok().flatten());
                    self.answer(Answer::Known(items_of(store, row.as_slice())));
                }
                let know = |rows: Vec<PeerRow>| {
                    let items = items_of(store, &rows);
                    self.answer(Answer::Known(items.clone()));
                    self.keep(Got::Peers(rows));
                    items
                };
                for answer in crate::bridge::stars::answers(got, know) {
                    self.answer(Answer::Stars(answer));
                }
            }
            Got::MediaView(got) => {
                let (answer, peers) = crate::bridge::media_view::answer(got, store);
                let _ = self.tx.send(Update::MediaView(answer));
                self.keep(Got::Peers(peers));
            }
            Got::QrBackdrops(list) => self.answer(Answer::QrBackdrops(list)),
            Got::Traits(kind, traits, docs) => {
                docs.iter().for_each(crate::bridge::know_document);
                self.answer(Answer::Traits(kind, Arc::new(traits)));
            }
            Got::Sublists(found) => {
                let ctx = Context::load(store);
                let list = (found.list.iter())
                    .filter_map(|(peer, top)| {
                        let row = found.peers.iter().find(|p| p.key == *peer)?;
                        Some(crate::bridge::sublist_item(store, &ctx, row, top))
                    })
                    .collect();
                self.answer(Answer::Sublists(list));
                self.keep(Got::Peers(found.peers));
            }
            Got::Gift(slug, found) => {
                let gift = found.and_then(|mut found| {
                    found.docs.iter().for_each(crate::bridge::know_document);
                    self.answer(Answer::Known(items_of(store, &found.peers)));
                    self.keep(Got::Peers(found.peers));
                    found.gifts.pop().map(Box::new)
                });
                self.answer(Answer::Gift(slug, gift));
            }
            Got::Value(slug, value) => self.answer(Answer::Value(slug, value)),
            Got::Photos(peer, photos) => self.answer(Answer::Photos(peer, photos)),
            got => self.keep(got),
        }
    }

    fn show_full(&self, store: &Storage, row: Option<PeerRow>, full: Option<(i32, Vec<u8>)>) {
        let Some(row) = row else { return };
        let key = ProfileKey::of(row.key);
        if let Some(view) = super::view_of(store, key, row, &full) {
            self.answer(Answer::View(Box::new(view)));
        }
    }
}

async fn common(client: Client, user: enums::InputUser, peer: PeerKey) -> Option<Got> {
    let mut all: Vec<PeerRow> = Vec::new();
    // Page by page: the next one after the last group's id.
    loop {
        let last = all.last().map_or(0, |p: &PeerRow| p.key.id);
        let page = profile::common_groups(&client, user.clone(), last).await;
        let page = or_log("common groups", page)?;
        let size = page.len();
        let fresh = page
            .into_iter()
            .filter(|p| !all.iter().any(|a| a.key == p.key))
            .collect::<Vec<_>>();
        let done = fresh.is_empty() || size < profile::COMMON_PAGE as usize;
        all.extend(fresh);
        if done {
            break;
        }
    }
    Some(Got::Common(peer, all))
}
