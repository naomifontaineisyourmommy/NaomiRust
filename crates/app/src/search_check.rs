//! A check of the search against Telegram Desktop: `TDR_SEARCH_CHECK=<file>`
//! runs the file's queries (one a line, an empty one for the empty search)
//! through the bridge on the user's account and prints what each tab would
//! show. Private data stays private: a row is its name's first letters and its
//! time, never a whole name or a text.

use std::time::{Duration, Instant};

use tdr_api::Config;
use tdr_data::search::{ChatFilter, MediaFilter as F, PeerScope, Scope};

use crate::bridge::search::{Answer, FoundItem, Request, SearchPeer};
use crate::bridge::{self, Command, Paths, Update};

const WAIT: Duration = Duration::from_secs(40);
/// Answers slower than this are printed with their time.
const SLOW: Duration = Duration::from_secs(3);
const ROWS: usize = 9;

fn letters(name: &str) -> String {
    name.chars().take(3).collect()
}

fn peers(list: &[SearchPeer]) -> String {
    let rows: Vec<_> = list
        .iter()
        .take(ROWS)
        .map(|p| letters(&p.item.name))
        .collect();
    format!("{} [{}]", list.len(), rows.join("|"))
}

fn messages(list: &[FoundItem]) -> String {
    let row = |f: &FoundItem| {
        let time = crate::present::short_date_and_time(f.message.date);
        format!("{} {} {}", letters(&f.chat.item.name), time.0, time.1)
    };
    let rows: Vec<_> = list.iter().take(ROWS).map(row).collect();
    format!("[{}]", rows.join("|"))
}

pub fn run(config: Config, paths: Paths, file: &str) {
    let queries = std::fs::read_to_string(file).unwrap_or_default();
    let (commands, mut updates) = bridge::start(config, paths);
    let _ = commands.send(Command::Search(Request::Open));
    let mut next = |until: &mut dyn FnMut(Answer) -> bool, wait: Duration| {
        let start = Instant::now();
        let end = start + wait;
        while Instant::now() < end {
            match updates.try_recv() {
                Ok(Update::Search(answer)) => {
                    if until(answer) {
                        if start.elapsed() > SLOW {
                            println!("  (after {:.1} s)", start.elapsed().as_secs_f32());
                        }
                        return;
                    }
                }
                Ok(_) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        println!("  (no answer)");
    };
    // The chat list and the suggestions come in parts: the last one counts.
    let mut last = None;
    next(
        &mut |a| {
            if let Answer::Suggest(s) = a {
                last = Some(s);
            }
            false
        },
        Duration::from_secs(15),
    );
    if let Some(s) = last {
        println!("top {}", peers(&s.top));
        println!("channels {}", peers(&s.channels));
        println!("similar {}", peers(&s.recommended));
        println!("apps {}", peers(&s.apps));
        println!("popular {}", peers(&s.popular));
        // The subscribers of the first channels without them.
        let unknown = || s.channels.iter().filter(|p| p.item.status.is_empty());
        let asked = unknown().take(ROWS).count();
        println!("channels without a count {}", unknown().count());
        let one = (s.channels.iter()).filter(|p| p.item.status.starts_with("1 "));
        println!("channels with a count of one {}", one.count());
        for peer in unknown().take(ROWS) {
            let _ = commands.send(Command::Search(Request::Count(peer.item.peer)));
        }
        let mut counted = 0;
        if asked > 0 {
            next(
                &mut |a| {
                    counted += usize::from(matches!(a, Answer::Count { .. }));
                    counted == asked
                },
                WAIT,
            );
        }
        println!("counted {counted} of {asked}");
    }
    for (i, query) in queries.lines().enumerate() {
        println!("== query {}", i + 1);
        if !query.is_empty() {
            for scope in [PeerScope::All, PeerScope::Channels, PeerScope::Bots] {
                let _ = commands.send(Command::Search(Request::Peers {
                    query: query.into(),
                    scope,
                    server: true,
                }));
                next(
                    &mut |a| match a {
                        Answer::Peers {
                            scope: s,
                            mine,
                            global,
                            done: true,
                            ..
                        } if s == scope => {
                            println!("{scope:?} mine {}", peers(&mine));
                            println!("{scope:?} global {}", peers(&global));
                            true
                        }
                        _ => false,
                    },
                    WAIT,
                );
            }
        }
        let media = |f| match f {
            F::Photo | F::Video if !query.is_empty() => Scope::MediaMessages(f),
            f => Scope::Media(f),
        };
        let mut scopes = [
            F::Photo,
            F::Video,
            F::Link,
            F::File,
            F::Music,
            F::RoundVoice,
        ]
        .map(media)
        .to_vec();
        if !query.is_empty() {
            scopes.insert(0, Scope::ChannelPosts);
            scopes.insert(
                0,
                Scope::Messages {
                    filter: ChatFilter::All,
                    from_archive: true,
                },
            );
            scopes.push(Scope::Messages {
                filter: ChatFilter::All,
                from_archive: false,
            });
            scopes.push(Scope::Archive);
        }
        // Photos by a query twice: the server counts again with the second page.
        let photos = Scope::MediaMessages(F::Photo);
        let pages = scopes.iter().cloned().flat_map(|s| {
            let second = (s == photos).then(|| (s.clone(), true));
            std::iter::once((s, false)).chain(second)
        });
        let mut has_next = false;
        let mut found: Vec<FoundItem> = Vec::new();
        for (scope, more) in pages {
            if more && !has_next {
                continue;
            }
            let _ = commands.send(Command::Search(Request::Messages {
                query: query.into(),
                scope: scope.clone(),
                more,
            }));
            next(
                &mut |a| match a {
                    Answer::Messages {
                        scope: s,
                        items,
                        total,
                        next,
                        ..
                    } if s == scope => {
                        has_next = next;
                        if matches!(scope, Scope::Messages { .. }) && found.is_empty() {
                            found = items.clone();
                        }
                        println!("{scope:?} {total} {}", messages(&items));
                        let archived = items.iter().filter(|i| i.chat.archived).count();
                        println!("  archived {archived} of {}", items.len());
                        true
                    }
                    _ => false,
                },
                WAIT,
            );
        }
        // Inside the threads (comments, topics) of found messages: every row
        // must belong to the thread.
        let threads = found.iter().filter_map(|f| {
            let root = f.message.thread_root?;
            Some((f, root))
        });
        for (f, root) in threads.take(3) {
            let peer = f.chat.item.peer;
            let scope = Scope::InChat {
                peer,
                topic: Some(root),
                from: None,
                tags: Vec::new(),
            };
            let _ = commands.send(Command::Search(Request::Messages {
                query: query.into(),
                scope: scope.clone(),
                more: false,
            }));
            next(
                &mut |a| match a {
                    Answer::Messages {
                        scope: s,
                        items,
                        total,
                        ..
                    } if s == scope => {
                        let inside = |i: &&FoundItem| {
                            i.message.thread_root == Some(root) || i.message.id == root
                        };
                        println!(
                            "in a thread total={total} loaded={} inside={} has_it={}",
                            items.len(),
                            items.iter().filter(inside).count(),
                            items.iter().any(|i| i.message.id == f.message.id),
                        );
                        true
                    }
                    _ => false,
                },
                WAIT,
            );
        }
        // The same words inside the first chats they were found in: the found
        // message must be there, with its sender. Kinds and counts only.
        let mut seen = Vec::new();
        for f in &found {
            let peer = f.chat.item.peer;
            if seen.len() == 4 || seen.contains(&peer) {
                continue;
            }
            seen.push(peer);
            let kind = f.chat.item.kind;
            let _ = commands.send(Command::Search(Request::Members {
                peer,
                query: String::new(),
            }));
            let mut members = 0;
            if matches!(kind, tdr_data::describe::PeerKind::Group) {
                next(
                    &mut |a| match a {
                        Answer::Members { peer: p, list, .. } if p == peer => {
                            members = list.len();
                            true
                        }
                        _ => false,
                    },
                    WAIT,
                );
            }
            let author = f.message.author.key;
            for from in [None, author] {
                let scope = Scope::InChat {
                    peer,
                    topic: None,
                    from,
                    tags: Vec::new(),
                };
                let _ = commands.send(Command::Search(Request::Messages {
                    query: query.into(),
                    scope: scope.clone(),
                    more: false,
                }));
                next(
                    &mut |a| match a {
                        Answer::Messages {
                            scope: s,
                            items,
                            total,
                            ..
                        } if s == scope => {
                            println!(
                                "in {kind:?} from={} total={total} loaded={} has_it={} senders={} members={members} of {:?}",
                                from.is_some(),
                                items.len(),
                                items.iter().any(|i| i.message.id == f.message.id),
                                items.iter().filter(|i| i.sender.is_some()).count(),
                                f.chat.item.status,
                            );
                            true
                        }
                        _ => false,
                    },
                    WAIT,
                );
            }
            let _ = commands.send(Command::Search(Request::Date {
                peer,
                topic: None,
                date: f.message.date,
            }));
            next(
                &mut |a| match a {
                    Answer::Date { peer: p, id, .. } if p == peer => {
                        println!("  date finds it: {}", id == Some(f.message.id));
                        true
                    }
                    _ => false,
                },
                WAIT,
            );
        }
    }
}
