//! Checks of the connection.

use super::*;

/// Breaks the connection while requests are in flight and checks they still complete.
pub(super) async fn selftest_reconnect() -> Result<()> {
    let client = logged_in()?;
    get_me(&client).await?;
    let home = client.home_dc();
    for round in 1..=3 {
        let t = Instant::now();
        let mut tasks = tokio::task::JoinSet::new();
        for _ in 0..10 {
            let c = client.clone();
            tasks.spawn(async move { c.invoke(&functions::help::GetNearestDc {}).await });
        }
        client.simulate_network_failure(home).await?;
        let mut ok = 0;
        while let Some(r) = tasks.join_next().await {
            r??;
            ok += 1;
        }
        let reconnected = loop {
            match client.next_event(Duration::from_secs(5)).await {
                Some(tdr_mtproto::Event::Reconnected) => break true,
                Some(_) => continue,
                None => break false,
            }
        };
        println!(
            "round {round}: socket dropped mid-flight, {ok}/10 requests answered in {}, reconnect event: {reconnected}",
            ms(t.elapsed())
        );
    }
    save_session(&client)?;
    Ok(())
}

/// Uses the account on another DC: cold (keys + authorization import), warm, and with the
/// connection prepared in the background while the home DC is busy.
///
/// The probe asks DC `dc` for the profile photo. If the photo lives elsewhere the server
/// answers `FILE_MIGRATE_X`, which still proves the request was authorized there.
pub(super) async fn selftest_dc(dc: i32) -> Result<()> {
    async fn probe(client: &Client, dc: i32, location: &enums::InputFileLocation) -> Result<()> {
        let request = functions::upload::GetFile {
            precise: false,
            cdn_supported: false,
            location: location.clone(),
            offset: 0,
            limit: 4096,
        };
        match client.invoke_in(dc, &request).await {
            Ok(_) => Ok(()),
            Err(Error::Rpc(e)) if e.is("FILE_MIGRATE") => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    let client = logged_in()?;
    let user = get_me(&client).await?;
    let enums::User::User(u) = &user else {
        bail!("no user")
    };
    let Some(enums::UserProfilePhoto::UserProfilePhoto(photo)) = &u.photo else {
        bail!("this test needs a profile photo");
    };
    let location: enums::InputFileLocation = types::InputPeerPhotoFileLocation {
        big: false,
        peer: enums::InputPeer::InputPeerSelf,
        photo_id: photo.photo_id,
    }
    .into();
    let known = client.session().dcs.get(&dc).is_some_and(|k| k.authorized);

    let t = Instant::now();
    probe(&client, dc, &location).await?;
    println!(
        "DC {dc}, first request ({}): {}",
        if known {
            "authorization already imported"
        } else {
            "new keys + authorization import"
        },
        ms(t.elapsed())
    );
    let t = Instant::now();
    probe(&client, dc, &location).await?;
    println!("DC {dc}, second request: {}", ms(t.elapsed()));
    save_session(&client)?;

    // Fresh starts where the app knows it will need DC `dc` (e.g. media stored there).
    let client = logged_in()?;
    let started = Instant::now();
    client.prepare_dc(dc);
    get_me(&client).await?;
    let t = Instant::now();
    probe(&client, dc, &location).await?;
    println!(
        "fresh start, DC {dc} prepared in background: request there {}, start → answer {}",
        ms(t.elapsed()),
        ms(started.elapsed())
    );
    save_session(&client)?;
    let client = logged_in()?;
    let started = Instant::now();
    get_me(&client).await?;
    let t = Instant::now();
    probe(&client, dc, &location).await?;
    println!(
        "fresh start, DC {dc} not prepared:         request there {}, start → answer {}",
        ms(t.elapsed()),
        ms(started.elapsed())
    );
    save_session(&client)?;
    Ok(())
}

/// Replaces the saved temporary key with one the server has never seen (as if it expired
/// or was destroyed) and checks that the client recovers by creating a new one.
pub(super) async fn selftest_unknown_key() -> Result<()> {
    let mut session = load_session()?.context("not logged in")?;
    let home = session.home_dc;
    let keys = session
        .dcs
        .get_mut(&home)
        .context("no keys for the home DC")?;
    keys.temp = Some(tdr_api::TempKey {
        key: tdr_crypto::AuthKey::from_bytes(tdr_crypto::random_bytes()),
        expires_at: i32::MAX,
        salt: 0,
    });
    let client = Client::new(config()?, session);
    let t = Instant::now();
    let user = get_me(&client).await?;
    println!(
        "server rejected the bogus key, client created a new one: answered in {} ({})",
        ms(t.elapsed()),
        if matches!(user, enums::User::User(_)) {
            "ok"
        } else {
            "unexpected"
        }
    );
    save_session(&client)?;
    Ok(())
}
