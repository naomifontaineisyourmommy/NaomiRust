//! Profiles, gifts, stories, Premium and Stars.

use super::*;

/// What Premium costs and whether the bot that sells it is known (nothing is
/// bought or sent).
pub(super) async fn probe_premium() -> Result<()> {
    let client = logged_in()?;
    for o in tdr_data::premium::options(&client).await? {
        println!(
            "{} months: {} {} (-{}%), {} a month, bot link read: {}",
            o.months,
            o.amount,
            o.currency,
            o.discount,
            o.per_month,
            tdr_data::premium::bot_of_url(&o.bot_url).is_some()
        );
    }
    let bot = tdr_data::premium::bot_username(&client).await?;
    println!("the config's bot: {}", bot.as_deref().unwrap_or("none"));
    Ok(())
}

/// "My Stars": kinds of transactions, packages, statistics and affiliate programs
/// (counts only; nothing is bought or joined).
pub(super) async fn probe_stars() -> Result<()> {
    use tdr_data::star_ref::{self, Sort};
    use tdr_data::stars::{self, Flow, Other};
    let client = logged_in()?;
    let status = stars::load(&client).await?;
    println!("status read, subscriptions: {}", status.subscriptions.len());
    let mut kinds: std::collections::BTreeMap<String, usize> = Default::default();
    for flow in [Flow::All, Flow::Incoming, Flow::Outgoing] {
        let (mut offset, mut count, mut pages) = (String::new(), 0, 0);
        loop {
            let page = stars::history(&client, flow, &offset).await?;
            count += page.history.len();
            pages += 1;
            if flow == Flow::All {
                for e in &page.history {
                    let other = match e.other {
                        Other::Peer(_) => "peer".to_string(),
                        other => format!("{other:?}"),
                    };
                    let known = e
                        .peer()
                        .is_none_or(|p| page.peers.iter().any(|r| r.key == p));
                    let (title, about) = e.row(None);
                    let kind = format!(
                        "{} {other}{}{}{}{}{}{}{}, title: {}, about: {}, peer known: {known}",
                        if e.incoming { "in" } else { "out" },
                        if e.unique().is_some() { " unique" } else { "" },
                        if e.gift.is_some() { " star-gift" } else { "" },
                        if e.converted() { " converted" } else { "" },
                        if e.resale { " resale" } else { "" },
                        if e.reaction { " reaction" } else { "" },
                        if e.commission > 0 { " commission" } else { "" },
                        if e.photo.is_some() || !e.media.is_empty() {
                            " picture"
                        } else {
                            ""
                        },
                        !title.is_empty(),
                        !about.is_empty(),
                    );
                    *kinds.entry(kind).or_default() += 1;
                }
            }
            match page.next.filter(|_| pages < 10) {
                Some(next) => offset = next,
                None => break,
            }
        }
        println!("{flow:?}: {count} in {pages} pages");
    }
    for (kind, count) in kinds {
        println!("  {count} x {kind}");
    }
    let packages = stars::packages(&client, None).await?;
    let hidden = packages.iter().filter(|p| p.extended).count();
    println!("packages: {}, {hidden} under More Options", packages.len());
    println!("frequent: {}", stars::frequent(&client).await?.len());
    let stats = stars::stats(&client, true).await?;
    println!(
        "statistics: graph of {} bytes, a rate: {}",
        stats.graph.map_or(0, |g| g.len()),
        stats.rate > 0.
    );
    let me = tdr_tl::enums::InputPeer::InputPeerSelf;
    for sort in [Sort::Profitability, Sort::Revenue, Sort::Date] {
        let page = star_ref::suggested(&client, me.clone(), sort, "").await?;
        println!(
            "programs by {sort:?}: {}, more: {}",
            page.list.len(),
            page.next.is_some()
        );
    }
    let (joined, _) = star_ref::connected(&client, me).await?;
    println!("joined: {}", joined.len());
    println!("recipients: {}", star_ref::recipients(&client).await?.len());
    Ok(())
}

/// Who has stories, as the strip and the rings count them (counts only).
pub(super) async fn probe_stories() -> Result<()> {
    let client = logged_in()?;
    let mut sync = Sync::new(client.clone(), open_cache()?)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs() as i32;
    let store = sync.store();
    let mut peers = Vec::new();
    for folder in [0, 1] {
        peers.extend(
            store
                .dialogs(folder, 100_000)?
                .iter()
                .map(|d| d.dialog.peer),
        );
    }
    let others = sync.story_candidates(peers.iter().copied());
    println!("{} chats, {} asked one by one", peers.len(), others.len());
    let started = std::time::Instant::now();
    let loaded = tdr_data::stories::load_all(&client, others).await?;
    println!(
        "loaded {} peers with stories in {} ms",
        loaded.stories.len(),
        started.elapsed().as_millis()
    );
    sync.apply_loaded_stories(&loaded, now)?;
    let stories = sync.stories();
    for (name, hidden) in [("strip", false), ("archive", true)] {
        let list = stories.list(hidden);
        println!(
            "{name}: {} peers, stories/unseen {:?}",
            list.len(),
            list.iter()
                .map(|(_, c)| (c.total, c.unread))
                .collect::<Vec<_>>()
        );
    }
    let counts = stories.counts();
    println!(
        "rings: {} peers, {} of them in the chat lists",
        counts.len(),
        peers.iter().filter(|p| counts.contains_key(p)).count()
    );
    Ok(())
}

/// Gifts and posted stories of the first chats that have them, or of one peer by
/// its username (counts only, nothing is sent).
pub(super) async fn probe_gifts(username: Option<&str>) -> Result<()> {
    use tdr_data::gifts;
    use tdr_data::tdr_tl::{enums, functions};
    let client = logged_in()?;
    let mut sync = Sync::new(client.clone(), open_cache()?)?;
    let peers: Vec<_> = match username {
        Some(name) => sync.resolve_username(name).await?.into_iter().collect(),
        None => (sync.store().dialogs(0, 60)?.iter())
            .map(|d| d.dialog.peer)
            .collect(),
    };
    if let (Some(_), Some(peer)) = (username, peers.first()) {
        probe_gift_pages(&client, &sync, *peer).await?;
    }
    let (mut asked, mut with_gifts, mut with_posts) = (0, 0, 0);
    for peer in peers {
        if peer.kind == tdr_data::tdr_storage::PeerKind::Chat {
            continue;
        }
        let Some(input) = sync.input_peer(peer) else {
            continue;
        };
        asked += 1;
        let filter = gifts::GiftsFilter::default();
        match gifts::saved(&client, input.clone(), filter, "").await {
            Ok(found) if found.total > 0 => {
                with_gifts += 1;
                let uniques: Vec<_> = (found.gifts.iter())
                    .filter_map(|g| g.unique.as_ref().map(|u| (g.kind, u)))
                    .collect();
                println!(
                    "gifts: {} of {}, {} unique, {} pinned, {} without a picture",
                    found.gifts.len(),
                    found.total,
                    uniques.len(),
                    found.gifts.iter().filter(|g| g.pinned).count(),
                    found.gifts.iter().filter(|g| g.doc == 0).count(),
                );
                if let Some((kind, unique)) = uniques.first() {
                    let (traits, docs) = gifts::traits(&client, *kind).await?;
                    println!(
                        "  traits: {} models, {} symbols, {} backdrops, {} documents",
                        traits.models.len(),
                        traits.symbols.len(),
                        traits.backdrops.len(),
                        docs.len()
                    );
                    let value = gifts::value(&client, &unique.slug).await;
                    println!("  value: {}", value.is_ok());
                    // What the "Value" row is made of: in the list and asked for one.
                    for (_, u) in uniques.iter().take(4) {
                        let request = functions::payments::GetUniqueStarGift {
                            slug: u.slug.clone(),
                        };
                        let enums::payments::UniqueStarGift::UniqueStarGift(a) =
                            client.invoke(&request).await?;
                        let one = match &a.gift {
                            enums::StarGift::Unique(g) => {
                                (g.value_usd_amount, g.value_week_ago_usd_amount)
                            }
                            _ => (None, None),
                        };
                        println!(
                            "  {}: {} and {}, alone {one:?}",
                            u.slug, u.value_usd, u.value_week_ago_usd
                        );
                    }
                }
            }
            Ok(_) => {}
            Err(e) => println!("gifts: {e}"),
        }
        match gifts::posts(&client, input, gifts::PostsOf::default(), 0).await {
            Ok(found) if found.total > 0 => {
                with_posts += 1;
                println!("posts: {} of {}", found.list.len(), found.total);
            }
            Ok(_) => {}
            Err(e) => println!("posts: {e}"),
        }
        if (with_gifts >= 4 && with_posts >= 3) || asked >= 30 {
            break;
        }
    }
    println!("asked {asked} chats: {with_gifts} with gifts, {with_posts} with posts");
    Ok(())
}

/// What a profile has and how long its parts take to load (counts only).
pub(super) async fn probe_profile(username: &str) -> Result<()> {
    use tdr_data::{gifts, profile};
    let client = logged_in()?;
    let mut sync = Sync::new(client.clone(), open_cache()?)?;
    let peer = (sync.resolve_username(username).await?).context("no such username")?;
    let input = sync.input_peer(peer).context("no such peer")?;
    let user = sync.input_user(peer).context("not a person")?;
    let t = Instant::now();
    let full = profile::full_user(&client, user.clone()).await?;
    println!("full info: {}", ms(t.elapsed()));
    sync.keep_full_user(peer, &full)?;
    let row = sync.store().peer(peer)?.context("no row")?;
    let info = profile::profile(&row, &sync.store().peer_full(peer)?);
    println!(
        "rating {:?}, collectible status {}, verified by {}, song {}, usernames {} ({} bought)",
        info.rating.map(|r| r.level),
        info.collectible.is_some(),
        info.verified_by.is_some(),
        info.music.is_some(),
        info.usernames.len(),
        info.collectible_names.len(),
    );
    if let Some(card) = &info.wallet {
        println!(
            "wallet: balance {}, staked {}, {} stickers, own colors {}, {} documents",
            card.balance > 0,
            card.staked > 0,
            card.stickers.len(),
            card.look.is_some(),
            info.docs.len()
        );
    }
    let t = Instant::now();
    let (list, docs) = gifts::collections(&client, input.clone()).await?;
    println!(
        "collections: {} with {} icons, {}",
        list.len(),
        docs.len(),
        ms(t.elapsed())
    );
    if let Some(first) = list.first() {
        let filter = gifts::GiftsFilter {
            collection: first.id,
            ..Default::default()
        };
        let page = gifts::saved(&client, input.clone(), filter, "").await?;
        println!("  the first: {} told, {} found", first.count, page.total);
    }
    let t = Instant::now();
    let (songs, total) = profile::music(&client, user, 0).await?;
    println!("songs: {} of {total}, {}", songs.len(), ms(t.elapsed()));
    if let Some(name) = info.collectible_names.first() {
        let item = profile::BoughtItem::Username(name.clone());
        match profile::bought_info(&client, &item).await {
            Ok((b, peers)) => println!(
                "bought username: owner {}, address {}, price {}, colors {}, {} peers",
                b.owner.is_some(),
                !b.owner_address.is_empty(),
                b.crypto_amount > 0,
                b.backdrop.is_some(),
                peers.len()
            ),
            Err(e) => println!("bought username: {e}"),
        }
    }
    let phone = tdr_data::describe::peer_info(&row).phone;
    if let Some(phone) = phone.filter(|p| p.starts_with("888")) {
        let item = profile::BoughtItem::Phone(phone);
        println!(
            "bought phone: {}",
            profile::bought_info(&client, &item).await.is_ok()
        );
    }
    let t = Instant::now();
    let counts = profile::counts(&client, input.clone(), None).await?;
    println!("counters {counts:?}: {}", ms(t.elapsed()));
    let saved = profile::saved_from(&client, input, "", 0).await?;
    println!("saved from them: {} of {}", saved.rows.len(), saved.total);
    Ok(())
}

/// One collectible by its link's name: what its value is made of.
pub(super) async fn probe_gift(slug: &str) -> Result<()> {
    use tdr_data::tdr_tl::{enums, functions};
    let client = logged_in()?;
    let request = functions::payments::GetUniqueStarGift { slug: slug.into() };
    let enums::payments::UniqueStarGift::UniqueStarGift(a) = client.invoke(&request).await?;
    if let enums::StarGift::Unique(g) = &a.gift {
        println!(
            "value {:?} {:?}, usd {:?}, a week ago {:?}, asked {:?}, released by: {}",
            g.value_amount,
            g.value_currency,
            g.value_usd_amount,
            g.value_week_ago_usd_amount,
            g.resell_amount,
            g.released_by.is_some()
        );
    }
    println!("{:?}", tdr_data::gifts::value(&client, slug).await);
    Ok(())
}

/// Several pages of gifts with every filter: how many came and how they parsed.
pub(super) async fn probe_gift_pages(
    client: &Client,
    sync: &Sync,
    peer: tdr_data::tdr_storage::PeerKey,
) -> Result<()> {
    use tdr_data::gifts::{self, GiftsFilter};
    let input = sync.input_peer(peer).context("no such peer")?;
    let none = GiftsFilter::default();
    let filters = [
        ("all", none),
        (
            "by value",
            GiftsFilter {
                by_value: true,
                ..none
            },
        ),
        (
            "without unique",
            GiftsFilter {
                skip_unique: true,
                ..none
            },
        ),
    ];
    for (name, filter) in filters {
        let (mut offset, mut list) = (String::new(), Vec::new());
        let (mut pages, mut came, mut unique, mut valued, mut owned) = (0, 0, 0, 0, 0);
        let (mut pinned, mut total) = (0, 0);
        let started = std::time::Instant::now();
        while pages < 12 {
            let page = gifts::saved(client, input.clone(), filter, &offset).await?;
            pages += 1;
            total = page.total;
            came += page.gifts.len();
            for g in &page.gifts {
                pinned += usize::from(g.pinned);
                if let Some(u) = &g.unique {
                    unique += 1;
                    valued += usize::from(u.value.is_some());
                    owned += usize::from(u.owner.is_some());
                }
            }
            gifts::add_page(&mut list, page.gifts);
            match page.next {
                Some(next) => offset = next,
                None => break,
            }
        }
        println!(
            "{name}: {came} of {total} in {pages} pages, {} in the list, {unique} unique \
             ({valued} with a value, {owned} with an owner), {pinned} pinned, {} ms",
            list.len(),
            started.elapsed().as_millis()
        );
    }
    Ok(())
}
