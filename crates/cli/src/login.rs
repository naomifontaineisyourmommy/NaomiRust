//! Signing in and out, the session.

use super::*;

pub(super) fn ms(d: Duration) -> String {
    format!("{:.1} ms", d.as_secs_f64() * 1000.0)
}

pub(super) async fn ping() -> Result<()> {
    let client = Client::new(config()?, SessionData::new(2));
    let t = Instant::now();
    let enums::NearestDc::NearestDc(dc) = client.invoke(&functions::help::GetNearestDc {}).await?;
    println!(
        "Cold start to first answer (permanent + temporary key, bind, initConnection): {}",
        ms(t.elapsed())
    );
    println!("  this DC {}, nearest DC {}", dc.this_dc, dc.nearest_dc);

    let t = Instant::now();
    let enums::Config::Config(cfg) = client.invoke(&functions::help::GetConfig {}).await?;
    println!(
        "help.getConfig: {} ({} DC options)",
        ms(t.elapsed()),
        cfg.dc_options.len()
    );

    let t = Instant::now();
    let n = 20;
    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..n {
        let c = client.clone();
        tasks.spawn(async move { c.invoke(&functions::help::GetNearestDc {}).await });
    }
    while let Some(r) = tasks.join_next().await {
        r??;
    }
    println!(
        "{n} parallel requests (batched into containers): {}",
        ms(t.elapsed())
    );
    Ok(())
}

pub(super) fn base64url(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for i in 0..=chunk.len() {
            out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

pub(super) fn print_qr(token: &[u8]) -> Result<()> {
    let url = format!("tg://login?token={}", base64url(token));
    let code = QrCode::new(url.as_bytes())?;
    let image = code
        .render::<unicode::Dense1x2>()
        .dark_color(unicode::Dense1x2::Light)
        .light_color(unicode::Dense1x2::Dark)
        .build();
    // Clear the screen so a refreshed code replaces the old one.
    print!("\x1b[2J\x1b[H");
    println!("{image}");
    println!("Scan with Telegram on your phone: Settings → Devices → Link Desktop Device.");
    println!("NaomiRust Desktop uses the Telegram API.");
    Ok(())
}

pub(super) fn prompt(label: &str) -> Result<String> {
    print!("{label}");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_string())
}

pub(super) enum LoginMethod {
    Qr,
    Phone,
}

pub(super) fn is_rpc(e: &Error, name: &str) -> bool {
    matches!(e, Error::Rpc(r) if r.is(name))
}

pub(super) async fn login(method: LoginMethod) -> Result<()> {
    match load_session() {
        Ok(Some(s)) if s.is_authorized() => bail!("already logged in; run `tdr logout` first"),
        Ok(_) => {}
        // A damaged session (e.g. cut short by a crash) is as good as none: log in anew.
        Err(e) => eprintln!("The saved session is damaged ({e}); logging in again."),
    }
    let client = Client::new(config()?, SessionData::new(2));
    let authorization = match method {
        LoginMethod::Qr => login_qr(&client).await?,
        LoginMethod::Phone => login_phone(&client).await?,
    };
    let enums::auth::Authorization::Authorization(a) = authorization else {
        bail!("this phone number has no Telegram account; sign up in an official app first");
    };
    client.mark_authorized();
    save_session(&client)?;
    println!(
        "\nLogged in as {} (DC {}).",
        user_name(&a.user),
        client.home_dc()
    );
    Ok(())
}

pub(super) async fn login_qr(client: &Client) -> Result<enums::auth::Authorization> {
    let cfg = client.config().clone();
    let mut shown_token = Vec::new();
    loop {
        let request = functions::auth::ExportLoginToken {
            api_id: cfg.api_id,
            api_hash: cfg.api_hash.clone(),
            except_ids: vec![],
        };
        let token = match client.invoke(&request).await {
            Ok(t) => t,
            Err(e) if is_rpc(&e, "SESSION_PASSWORD_NEEDED") => return check_password(client).await,
            Err(e) => return Err(e.into()),
        };
        match token {
            enums::auth::LoginToken::LoginToken(t) => {
                if t.token[..] != shown_token[..] {
                    print_qr(&t.token)?;
                    shown_token = t.token.to_vec();
                }
                // `updateLoginToken` (or any update) wakes us up; otherwise re-check soon.
                client.next_event(Duration::from_secs(5)).await;
            }
            enums::auth::LoginToken::MigrateTo(m) => {
                client.set_home_dc(m.dc_id);
                match client
                    .invoke(&functions::auth::ImportLoginToken { token: m.token })
                    .await
                {
                    Ok(enums::auth::LoginToken::Success(s)) => return Ok(s.authorization),
                    Ok(_) => bail!("unexpected answer to auth.importLoginToken"),
                    Err(e) if is_rpc(&e, "SESSION_PASSWORD_NEEDED") => {
                        return check_password(client).await;
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            enums::auth::LoginToken::Success(s) => return Ok(s.authorization),
        }
    }
}

pub(super) async fn login_phone(client: &Client) -> Result<enums::auth::Authorization> {
    let cfg = client.config().clone();
    let phone = prompt("Phone number (international format, e.g. +7…): ")?;
    let sent = client
        .invoke(&functions::auth::SendCode {
            phone_number: phone.clone(),
            api_id: cfg.api_id,
            api_hash: cfg.api_hash.clone(),
            settings: types::CodeSettings {
                allow_flashcall: false,
                current_number: false,
                allow_app_hash: false,
                allow_missed_call: false,
                allow_firebase: false,
                unknown_number: false,
                logout_tokens: None,
                token: None,
                app_sandbox: None,
                sim_status: None,
            }
            .into(),
        })
        .await?;
    let (hash, kind) = match sent {
        enums::auth::SentCode::SentCode(s) => (s.phone_code_hash, s.r#type),
        enums::auth::SentCode::Success(s) => return Ok(s.authorization),
        enums::auth::SentCode::PaymentRequired(_) => {
            bail!("Telegram requires a payment to send the code to this number");
        }
    };
    let where_ = match kind {
        enums::auth::SentCodeType::App(_) => "in Telegram on your other device",
        enums::auth::SentCodeType::Sms(_)
        | enums::auth::SentCodeType::SmsWord(_)
        | enums::auth::SentCodeType::SmsPhrase(_) => "by SMS",
        enums::auth::SentCodeType::Call(_) => "by a phone call",
        enums::auth::SentCodeType::EmailCode(_) => "by email",
        _ => "",
    };
    loop {
        let code = prompt(&format!("Code (sent {where_}): "))?;
        let result = client
            .invoke(&functions::auth::SignIn {
                auto_code_entry: false,
                phone_number: phone.clone(),
                phone_code_hash: hash.clone(),
                phone_code: Some(code),
                email_verification: None,
            })
            .await;
        match result {
            Ok(a) => return Ok(a),
            Err(e) if is_rpc(&e, "SESSION_PASSWORD_NEEDED") => return check_password(client).await,
            Err(e) if is_rpc(&e, "PHONE_CODE_INVALID") => println!("Wrong code, try again."),
            Err(e) => return Err(e.into()),
        }
    }
}

pub(super) async fn check_password(client: &Client) -> Result<enums::auth::Authorization> {
    let enums::account::Password::Password(pw) =
        client.invoke(&functions::account::GetPassword {}).await?;
    let algo = match pw.current_algo {
        Some(enums::PasswordKdfAlgo::SHA256SHA256PBKDF2HMACSHA512iter100000SHA256ModPow(a)) => a,
        _ => bail!("unsupported password algorithm; update the client"),
    };
    let (Some(srp_b), Some(srp_id)) = (pw.srp_b, pw.srp_id) else {
        bail!("server did not send SRP parameters");
    };
    let hint = pw.hint.map(|h| format!(" (hint: {h})")).unwrap_or_default();
    loop {
        let password = rpassword::prompt_password(format!("Cloud password{hint}: "))?;
        let params = tdr_crypto::srp::SrpParams {
            salt1: &algo.salt1,
            salt2: &algo.salt2,
            g: algo.g as u32,
            p: &algo.p,
            srp_b: &srp_b,
        };
        // PBKDF2 with 100k iterations: keep it off the async runtime threads.
        let (s1, s2, pw) = (
            algo.salt1.clone(),
            algo.salt2.clone(),
            password.into_bytes(),
        );
        let hash =
            tokio::task::spawn_blocking(move || tdr_crypto::srp::password_hash(&pw, &s1, &s2))
                .await?;
        let answer = tdr_crypto::srp::compute_with_hash(&params, &hash)
            .context("bad SRP parameters from server")?;
        let check = functions::auth::CheckPassword {
            password: types::InputCheckPasswordSRP {
                srp_id,
                a: answer.a.into(),
                m1: answer.m1.into(),
            }
            .into(),
        };
        match client.invoke(&check).await {
            Ok(auth) => return Ok(auth),
            Err(e) if is_rpc(&e, "PASSWORD_HASH_INVALID") => println!("Wrong password, try again."),
            Err(e) => return Err(e.into()),
        }
    }
}

pub(super) fn user_name(user: &enums::User) -> String {
    match user {
        enums::User::User(u) => {
            let mut name = u.first_name.clone().unwrap_or_default();
            if let Some(last) = &u.last_name {
                name.push(' ');
                name.push_str(last);
            }
            if let Some(username) = &u.username {
                name.push_str(&format!(" (@{username})"));
            }
            name
        }
        enums::User::Empty(u) => format!("deleted user {}", u.id),
    }
}

pub(super) async fn get_me(client: &Client) -> Result<enums::User> {
    let mut users = client
        .invoke(&functions::users::GetUsers {
            id: vec![enums::InputUser::InputUserSelf],
        })
        .await?;
    users.pop().context("server returned no user")
}

pub(super) async fn me() -> Result<()> {
    let client = logged_in()?;
    let had_temp_key = client
        .session()
        .dcs
        .get(&client.home_dc())
        .is_some_and(|d| d.temp.is_some());
    let t = Instant::now();
    let user = get_me(&client).await?;
    let elapsed = t.elapsed();
    save_session(&client)?;
    println!("{}", user_name(&user));
    eprintln!(
        "\nstart → answer: {} (DC {}, {})",
        ms(elapsed),
        client.home_dc(),
        if had_temp_key {
            "saved temporary key"
        } else {
            "new temporary key"
        }
    );
    Ok(())
}

/// A login as the window starts it (`tdr_data::login::run`): the kinds of the first
/// events only (no tokens, no numbers). The session goes to a temporary file.
pub(super) async fn probe_login() -> Result<()> {
    use tdr_data::login::{LoginEvent, run};
    let client = Client::new(config()?, SessionData::new(2));
    let path = std::env::temp_dir().join("tdr-probe-login.bin");
    let (cmd_tx, cmd_rx) = tokio::sync::mpsc::unbounded_channel();
    let (ev_tx, mut ev_rx) = tokio::sync::mpsc::unbounded_channel();
    let task = tokio::spawn(run(client, path.clone(), true, cmd_rx, ev_tx));
    let started = Instant::now();
    let mut seen = 0;
    while seen < 2 {
        match tokio::time::timeout(Duration::from_secs(20), ev_rx.recv()).await {
            Ok(Some(LoginEvent::QrCode(url))) => {
                println!(
                    "QR code after {}: {} chars, tg://login link: {}",
                    ms(started.elapsed()),
                    url.len(),
                    url.starts_with("tg://login?token=")
                );
                seen += 1;
            }
            Ok(Some(LoginEvent::Countries { list, nearest })) => {
                println!(
                    "countries after {}: {} codes, nearest known: {}",
                    ms(started.elapsed()),
                    list.len(),
                    !nearest.is_empty()
                );
                seen += 1;
            }
            Ok(Some(LoginEvent::Error(e))) => println!("error: {e}"),
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => break,
        }
    }
    drop(cmd_tx);
    task.abort();
    let _ = std::fs::remove_file(path);
    Ok(())
}

pub(super) async fn logout() -> Result<()> {
    let client = logged_in()?;
    match client.invoke(&functions::auth::LogOut {}).await {
        Ok(_) => {}
        Err(Error::Rpc(e)) if e.code == 401 => {}
        Err(e) => return Err(e.into()),
    }
    match std::fs::remove_file(session_path()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    println!("Logged out.");
    Ok(())
}
