//! NaomiRust's own settings (not tdesktop's), shown in Settings under
//! "NaomiRust Settings": `key=value` lines in `data/naomirust.txt`
//! (`naomirust-demo.txt` for the demo).

use std::sync::atomic::{AtomicBool, Ordering};

static DEMO: AtomicBool = AtomicBool::new(false);
/// "Highlight monospaced text": the band under one-line code at the mouse and
/// its "Click to copy" hint.
static HIGHLIGHT_MONO: AtomicBool = AtomicBool::new(true);
/// "Glow while transcribing": the light around a voice message or a round
/// video the local recognizer is working on. Off by default.
static TRANSCRIPT_GLOW: AtomicBool = AtomicBool::new(false);

/// "Show all media in Downloads folder": photos, videos and music shown in
/// chats are saved to the Downloads folder too. Off: only what tdesktop puts
/// there by itself (files up to 8 MB of private chats and groups) and what
/// the user downloads. On by default.
static ALL_MEDIA_IN_DOWNLOADS: AtomicBool = AtomicBool::new(true);
/// "Hide Third-Party Verification": no icons of organizations' own
/// verification (`botVerification`) by the names. Off by default.
static HIDE_THIRD_PARTY_VERIFICATION: AtomicBool = AtomicBool::new(false);
/// "Hide News in main menu". Off by default.
static HIDE_NEWS: AtomicBool = AtomicBool::new(false);
/// "Separate bars for music and voice messages" over the chat. Off by default.
static SEPARATE_PLAYERS: AtomicBool = AtomicBool::new(false);
/// "Hide affiliate programs" of mini apps. Off by default.
static HIDE_AFFILIATE: AtomicBool = AtomicBool::new(false);
/// "Skip muted chats in menu counters": the accounts' unread counters in the
/// main menu. Off by default.
static MENU_SKIPS_MUTED: AtomicBool = AtomicBool::new(false);
/// "Open links without warning": no "Open this link?" box. Off by default.
static OPEN_LINKS_SILENTLY: AtomicBool = AtomicBool::new(false);
/// "Show file size and download progress": also where tdesktop doesn't show them.
/// On by default.
static SHOW_DOWNLOAD_SIZES: AtomicBool = AtomicBool::new(true);
/// "Share files between accounts": what one account downloaded is used by the
/// others. On by default.
static SHARE_FILES: AtomicBool = AtomicBool::new(true);
/// "Animated stickers on GRAM card". On by default; the original
/// shows their first frames.
static ANIMATED_CARD_STICKERS: AtomicBool = AtomicBool::new(true);

/// `sendFilesWay` (`tdr_attach::SendFilesWay::serialize`): photos or files, grouped or not,
/// in high quality or not; what was chosen with "Remember this choice".
static SEND_FILES_WAY: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// `kScaleMin`, `kScaleMax` (`MaxScaleForRatio(1)`), percent.
pub const SCALE_MIN: u32 = 50;
pub const SCALE_MAX: u32 = 300;
/// `videoVolume`: of the media viewer's videos, percent (`kDefaultVolume`).
static VIDEO_VOLUME: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(90);
/// `videoPlaybackSpeed`, percent, and `videoQuality` (`media_view::quality`: SD by itself).
static VIDEO_SPEED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(100);
static VIDEO_QUALITY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(480 << 2);
/// `cConfigScale`: the interface scale in percent, 0 for the display's
/// (`kScaleAuto`, "Default interface scale").
static INTERFACE_SCALE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// `style::CheckScale`.
fn check_scale(percent: u32) -> u32 {
    if percent == 0 {
        0
    } else {
        percent.clamp(SCALE_MIN, SCALE_MAX)
    }
}

pub fn interface_scale() -> u32 {
    INTERFACE_SCALE.load(Ordering::Relaxed)
}

pub fn set_interface_scale(percent: u32) {
    INTERFACE_SCALE.store(check_scale(percent), Ordering::Relaxed);
    save();
}

/// Tells GPUI: windows opened from now on have the chosen scale.
pub fn apply_interface_scale() {
    let percent = interface_scale();
    gpui::set_interface_scale((percent != 0).then_some(percent as f32 / 100.));
}

fn path() -> std::path::PathBuf {
    crate::data_dir().join(if DEMO.load(Ordering::Relaxed) {
        "naomirust-demo.txt"
    } else {
        "naomirust.txt"
    })
}

/// Reads the settings (defaults for what is missing).
pub fn load(demo: bool) {
    DEMO.store(demo, Ordering::Relaxed);
    let text = std::fs::read_to_string(path()).unwrap_or_default();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let on = value.trim() != "0";
        match key.trim() {
            "highlight_mono" => HIGHLIGHT_MONO.store(on, Ordering::Relaxed),
            // Not the old "keep_local_drafts": it was on by default and every save
            // wrote it, so an old value tells nothing about the user's choice.
            "ignore_empty_drafts" => {
                tdr_data::KEEP_LOCAL_DRAFTS.store(on, Ordering::Relaxed);
            }
            "transcript_glow" => TRANSCRIPT_GLOW.store(on, Ordering::Relaxed),
            "all_media_in_downloads" => ALL_MEDIA_IN_DOWNLOADS.store(on, Ordering::Relaxed),
            "hide_third_party_verification" => {
                HIDE_THIRD_PARTY_VERIFICATION.store(on, Ordering::Relaxed);
            }
            "hide_news" => HIDE_NEWS.store(on, Ordering::Relaxed),
            "separate_players" => SEPARATE_PLAYERS.store(on, Ordering::Relaxed),
            "hide_affiliate_programs" => HIDE_AFFILIATE.store(on, Ordering::Relaxed),
            "menu_skips_muted" => MENU_SKIPS_MUTED.store(on, Ordering::Relaxed),
            "open_links_silently" => OPEN_LINKS_SILENTLY.store(on, Ordering::Relaxed),
            "show_download_sizes" => SHOW_DOWNLOAD_SIZES.store(on, Ordering::Relaxed),
            "share_files" => SHARE_FILES.store(on, Ordering::Relaxed),
            "animated_card_stickers" => ANIMATED_CARD_STICKERS.store(on, Ordering::Relaxed),
            "video_volume" => {
                let percent = value.trim().parse().unwrap_or(90).min(100);
                VIDEO_VOLUME.store(percent, Ordering::Relaxed);
            }
            "video_speed" => {
                let percent = value.trim().parse().unwrap_or(100).clamp(50, 250);
                VIDEO_SPEED.store(percent, Ordering::Relaxed);
            }
            "video_quality" => {
                VIDEO_QUALITY.store(value.trim().parse().unwrap_or(480 << 2), Ordering::Relaxed);
            }
            "send_files_way" => {
                SEND_FILES_WAY.store(value.trim().parse().unwrap_or(0), Ordering::Relaxed);
            }
            "interface_scale" => {
                let percent = check_scale(value.trim().parse().unwrap_or(0));
                INTERFACE_SCALE.store(percent, Ordering::Relaxed);
            }
            _ => {}
        }
    }
    // `-scale` of tdesktop's command line: for this run (demo checks).
    if let Some(percent) = std::env::args().find_map(|a| a.strip_prefix("--scale=")?.parse().ok()) {
        INTERFACE_SCALE.store(check_scale(percent), Ordering::Relaxed);
    }
    apply_interface_scale();
}

fn save() {
    let text = format!(
        "highlight_mono={}\nignore_empty_drafts={}\ntranscript_glow={}\n\
         all_media_in_downloads={}\nhide_third_party_verification={}\nhide_news={}\nseparate_players={}\n\
         menu_skips_muted={}\nopen_links_silently={}\nshow_download_sizes={}\nshare_files={}\n\
         interface_scale={}\nanimated_card_stickers={}\n\
         hide_affiliate_programs={}\nvideo_volume={}\nvideo_speed={}\nvideo_quality={}\n\
         send_files_way={}\n",
        u8::from(highlight_mono()),
        u8::from(keep_local_drafts()),
        u8::from(transcript_glow()),
        u8::from(all_media_in_downloads()),
        u8::from(hide_third_party_verification()),
        u8::from(hide_news()),
        u8::from(separate_players()),
        u8::from(menu_skips_muted()),
        u8::from(open_links_silently()),
        u8::from(show_download_sizes()),
        u8::from(share_files()),
        interface_scale(),
        u8::from(animated_card_stickers()),
        u8::from(hide_affiliate()),
        VIDEO_VOLUME.load(Ordering::Relaxed),
        VIDEO_SPEED.load(Ordering::Relaxed),
        video_quality(),
        send_files_way(),
    );
    if let Err(e) = tdr_api::write_atomic(&path(), text.as_bytes()) {
        tracing::error!("settings: {e}");
    }
}

/// 0..1.
pub fn video_volume() -> f32 {
    VIDEO_VOLUME.load(Ordering::Relaxed) as f32 / 100.
}

pub fn set_video_volume(volume: f32) {
    let percent = (volume.clamp(0., 1.) * 100.).round() as u32;
    VIDEO_VOLUME.store(percent, Ordering::Relaxed);
    save();
}

pub fn video_speed() -> f64 {
    f64::from(VIDEO_SPEED.load(Ordering::Relaxed)) / 100.
}

pub fn set_video_speed(speed: f64) {
    let percent = (speed.clamp(0.5, 2.5) * 100.).round() as u32;
    VIDEO_SPEED.store(percent, Ordering::Relaxed);
    save();
}

pub fn video_quality() -> u32 {
    VIDEO_QUALITY.load(Ordering::Relaxed)
}

pub fn set_video_quality(quality: u32) {
    VIDEO_QUALITY.store(quality, Ordering::Relaxed);
    save();
}

pub fn send_files_way() -> i32 {
    SEND_FILES_WAY.load(Ordering::Relaxed)
}

pub fn set_send_files_way(way: i32) {
    SEND_FILES_WAY.store(way, Ordering::Relaxed);
    save();
}

pub fn highlight_mono() -> bool {
    HIGHLIGHT_MONO.load(Ordering::Relaxed)
}

pub fn set_highlight_mono(on: bool) {
    HIGHLIGHT_MONO.store(on, Ordering::Relaxed);
    save();
}

/// "Ignore empty drafts from server": our fix for drafts
/// (`tdr_data::drafts`, `Drafts::keep_local_on_empty_cloud`). Off by default.
pub fn keep_local_drafts() -> bool {
    tdr_data::KEEP_LOCAL_DRAFTS.load(Ordering::Relaxed)
}

pub fn set_keep_local_drafts(on: bool) {
    tdr_data::KEEP_LOCAL_DRAFTS.store(on, Ordering::Relaxed);
    save();
}

pub fn transcript_glow() -> bool {
    TRANSCRIPT_GLOW.load(Ordering::Relaxed)
}

pub fn set_transcript_glow(on: bool) {
    TRANSCRIPT_GLOW.store(on, Ordering::Relaxed);
    save();
}

pub fn animated_card_stickers() -> bool {
    ANIMATED_CARD_STICKERS.load(Ordering::Relaxed)
}

pub fn set_animated_card_stickers(on: bool) {
    ANIMATED_CARD_STICKERS.store(on, Ordering::Relaxed);
    save();
}

pub fn all_media_in_downloads() -> bool {
    ALL_MEDIA_IN_DOWNLOADS.load(Ordering::Relaxed)
}

pub fn set_all_media_in_downloads(on: bool) {
    ALL_MEDIA_IN_DOWNLOADS.store(on, Ordering::Relaxed);
    save();
}

pub fn hide_third_party_verification() -> bool {
    HIDE_THIRD_PARTY_VERIFICATION.load(Ordering::Relaxed)
}

pub fn set_hide_third_party_verification(on: bool) {
    HIDE_THIRD_PARTY_VERIFICATION.store(on, Ordering::Relaxed);
    save();
}

pub fn hide_news() -> bool {
    HIDE_NEWS.load(Ordering::Relaxed)
}

pub fn set_hide_news(on: bool) {
    HIDE_NEWS.store(on, Ordering::Relaxed);
    save();
}

pub fn separate_players() -> bool {
    SEPARATE_PLAYERS.load(Ordering::Relaxed)
}

pub fn set_separate_players(on: bool) {
    SEPARATE_PLAYERS.store(on, Ordering::Relaxed);
    save();
}

pub fn hide_affiliate() -> bool {
    HIDE_AFFILIATE.load(Ordering::Relaxed)
}

pub fn set_hide_affiliate(on: bool) {
    HIDE_AFFILIATE.store(on, Ordering::Relaxed);
    save();
}

pub fn menu_skips_muted() -> bool {
    MENU_SKIPS_MUTED.load(Ordering::Relaxed)
}

pub fn set_menu_skips_muted(on: bool) {
    MENU_SKIPS_MUTED.store(on, Ordering::Relaxed);
    save();
}

pub fn open_links_silently() -> bool {
    OPEN_LINKS_SILENTLY.load(Ordering::Relaxed)
}

pub fn set_open_links_silently(on: bool) {
    OPEN_LINKS_SILENTLY.store(on, Ordering::Relaxed);
    save();
}

pub fn show_download_sizes() -> bool {
    SHOW_DOWNLOAD_SIZES.load(Ordering::Relaxed)
}

pub fn set_show_download_sizes(on: bool) {
    SHOW_DOWNLOAD_SIZES.store(on, Ordering::Relaxed);
    save();
}

pub fn share_files() -> bool {
    SHARE_FILES.load(Ordering::Relaxed)
}

pub fn set_share_files(on: bool) {
    SHARE_FILES.store(on, Ordering::Relaxed);
    save();
}
