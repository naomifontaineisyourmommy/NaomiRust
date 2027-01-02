//! `tdr` — console client for exercising the protocol stack.
//!
//! The session lives in `data/session.bin` (git-ignored). Environment:
//! `TDR_KEEP_TEMP_KEYS=0` forgets temporary (PFS) keys on exit, as tdesktop does;
//! `TDR_LOG=info` logs.

mod chats;
mod login;
mod probe_chats;
mod probe_emoji;
mod probe_media;
mod probe_profile;
mod selftest;

use std::io::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use qrcode::QrCode;
use qrcode::render::unicode;
use tdr_api::{Client, Config, Error, SessionData};
use tdr_data::tdr_storage::{
    DialogView, FileCache, FileCacheConfig, MessageRow, PeerKey, PeerKind, Storage,
};
use tdr_data::{Applied, Sync};
use tdr_tl::{enums, functions, types};

use chats::*;
use login::*;
use probe_chats::*;
use probe_emoji::*;
use probe_media::*;
use probe_profile::*;
use selftest::*;

const USAGE: &str = "\
usage:
  tdr ping            connect to Telegram with fresh keys and time each step
  tdr login           log in by scanning a QR code (Settings → Devices → Link Desktop Device)
  tdr login phone     log in with a phone number and a code
  tdr me              show the logged-in account (with connection timings)
  tdr dialogs [N]     the first N chats: instantly from the cache, then synced (default 20)
  tdr history I [N]   the last N messages (default 30) of chat number I from `tdr dialogs`
  tdr files [clear]   size of the file cache, or clear it
  tdr watch [SECS]    print new messages as they arrive (Ctrl+C to stop)
  tdr avatar          download your profile photo to data/avatar.jpg
  tdr logout          log out and delete the local session

environment:
  TDR_KEEP_TEMP_KEYS=0   forget temporary (PFS) keys on exit, as tdesktop does (slower start)
  TDR_LOG=info           show connection logs
  TDR_ACCOUNT=2          use another account of the app (data/accounts/2)";

/// `TDR_ACCOUNT=2` works with another account of the app.
fn data_dir() -> PathBuf {
    let data = tdr_api::data_dir(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    match std::env::var("TDR_ACCOUNT") {
        Ok(id) if !id.is_empty() && id != "1" => data.join("accounts").join(id),
        _ => data,
    }
}

fn session_path() -> PathBuf {
    data_dir().join("session.bin")
}

fn config() -> Result<Config> {
    let (Some(id), Some(hash)) = (option_env!("TDR_API_ID"), option_env!("TDR_API_HASH")) else {
        bail!(
            "API credentials are missing: copy .env.example to .env, fill in api_id/api_hash \
             from https://my.telegram.org and rebuild"
        );
    };
    let mut c = Config::new(id.parse().context("TDR_API_ID must be a number")?, hash);
    if std::env::var("TDR_KEEP_TEMP_KEYS").is_ok_and(|v| v == "0") {
        c.persist_temp_keys = false;
    }
    Ok(c)
}

fn load_session() -> Result<Option<SessionData>> {
    match std::fs::read(session_path()) {
        Ok(d) => Ok(Some(SessionData::from_bytes(&d)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn save_session(client: &Client) -> Result<()> {
    std::fs::create_dir_all(data_dir())?;
    client.save_session(&session_path())?;
    Ok(())
}

/// Client for a logged-in account.
fn logged_in() -> Result<Client> {
    let session = load_session()?.context("not logged in; run `tdr login` first")?;
    if !session.is_authorized() {
        bail!("the saved session is not logged in; run `tdr login`");
    }
    Ok(Client::new(config()?, session))
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("TDR_LOG")
                .unwrap_or_else(|_| "warn".into()),
        )
        .with_writer(std::io::stderr)
        .init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["ping"] => ping().await,
        ["login"] | ["login", "qr"] => login(LoginMethod::Qr).await,
        ["login", "phone"] => login(LoginMethod::Phone).await,
        ["me"] => me().await,
        ["dialogs"] => dialogs(20).await,
        ["dialogs", n] => dialogs(n.parse().context("N must be a number")?).await,
        ["history", n] => history(n.parse().context("chat number")?, 30).await,
        ["history", n, count] => {
            history(
                n.parse().context("chat number")?,
                count.parse().context("count")?,
            )
            .await
        }
        ["files"] => files_info(),
        ["files", "clear"] => files_clear(),
        ["watch"] => watch(None).await,
        ["watch", secs] => watch(Some(secs.parse().context("seconds must be a number")?)).await,
        ["avatar"] => avatar().await,
        ["probe", "dialogs", needle] => probe_dialogs(needle).await,
        ["probe", "saved", offset] => probe_saved(offset.parse().context("message id")?).await,
        ["probe", "peer-dialog", id] => probe_peer_dialog(id.parse().context("user id")?).await,
        ["probe", "keep", id] => probe_keep(id.parse().context("user id")?, true).await,
        ["probe", "relist", id] => probe_keep(id.parse().context("user id")?, false).await,
        ["probe", "entities"] => probe_entities(),
        ["probe", "bank-card", number] => probe_bank_card(number).await,
        ["probe", "folders"] => probe_folders().await,
        ["probe", "posts-left", query] => probe_posts_left(query).await,
        ["probe", "stories"] => probe_stories().await,
        ["probe", "gifts"] => probe_gifts(None).await,
        ["probe", "stars"] => probe_stars().await,
        ["probe", "gifts", username] => probe_gifts(Some(username)).await,
        ["probe", "profile", username] => probe_profile(username).await,
        ["probe", "saved-chats"] => probe_saved_chats().await,
        ["probe", "gift", slug] => probe_gift(slug).await,
        ["probe", "polls"] => probe_polls().await,
        ["probe", "strings", path] => probe_strings(path).await,
        ["probe", "members"] => probe_members().await,
        ["probe", "post", channel, from, to] => probe_post(
            channel.parse().context("channel id")?,
            from.parse().context("from id")?,
            to.parse().context("to id")?,
        ),
        ["probe", "emoji"] => probe_emoji().await,
        ["probe", "stickers", set] => probe_stickers(set).await,
        ["probe", "message-types"] => probe_message_types(50).await,
        ["probe", "message-types", seconds] => {
            probe_message_types(seconds.parse().context("seconds")?).await
        }
        ["probe", "emoji-speed"] => probe_emoji_speed().await,
        ["probe", "saved-emoji", dir] => probe_saved_emoji(dir).await,
        ["probe", "login"] => probe_login().await,
        ["probe", "media"] => probe_media().await,
        ["probe", "invoices"] => probe_invoices().await,
        ["probe", "download-speed"] => probe_download_speed().await,
        ["probe", "cache-layers"] => probe_cache_layers(),
        ["probe", "premium"] => probe_premium().await,
        ["probe", "devices"] => probe_devices(),
        ["probe", "record"] => probe_record(),
        ["probe", "transcribe"] => probe_transcribe(false, false).await,
        ["probe", "transcribe", "round"] => probe_transcribe(true, false).await,
        ["probe", "transcribe", "live"] => probe_transcribe(false, true).await,
        ["logout"] => logout().await,
        ["selftest", "reconnect"] => selftest_reconnect().await,
        ["selftest", "unknown-key"] => selftest_unknown_key().await,
        ["selftest", "dc", n] => selftest_dc(n.parse().context("DC must be a number")?).await,
        _ => {
            println!("{USAGE}");
            Ok(())
        }
    }
}

fn cache_path() -> PathBuf {
    data_dir().join("cache.sqlite")
}

fn open_cache() -> Result<Storage> {
    std::fs::create_dir_all(data_dir())?;
    Ok(Storage::open(cache_path())?)
}
