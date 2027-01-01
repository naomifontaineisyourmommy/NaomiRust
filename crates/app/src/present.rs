//! Texts the UI shows for times, media, service messages and statuses, in tdesktop's
//! wording (`Telegram/Resources/langs/lang.strings`, English) and with its rules
//! (`Ui::FormatDialogsDate`, `Data::OnlineText`, `HistoryItem::notificationText`).
//! Localization comes later; until then these are the English strings.

use chrono::{DateTime, Datelike, Local, TimeZone};
use tdr_data::describe::{DateFlags, Lastseen, Media, Service};

/// The server's clock minus this computer's, in seconds.
static SERVER_TIME_OFFSET: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// tdesktop shows server timestamps on this computer's clock (`base::unixtime::parse`
/// subtracts the server-local difference), so a message sent now shows the time the
/// taskbar does.
pub fn set_server_time_offset(offset: i32) {
    SERVER_TIME_OFFSET.store(offset, std::sync::atomic::Ordering::Relaxed);
}

/// The server's time now.
pub fn server_now() -> i64 {
    let offset = SERVER_TIME_OFFSET.load(std::sync::atomic::Ordering::Relaxed);
    Local::now().timestamp() + i64::from(offset)
}

/// A server timestamp as local time on this computer's clock.
pub fn local(date: i32) -> Option<DateTime<Local>> {
    let offset = SERVER_TIME_OFFSET.load(std::sync::atomic::Ordering::Relaxed);
    Local
        .timestamp_opt(i64::from(date) - i64::from(offset), 0)
        .single()
}

/// The system's short date and time formats as `chrono` patterns: tdesktop formats
/// with `QLocale()`, which on Windows follows the regional settings
/// (`LOCALE_SSHORTDATE`, `LOCALE_SSHORTTIME`).
struct SystemFormats {
    date: String,
    time: String,
    long_date: String,
    long_time: String,
}

#[derive(Clone, Copy)]
enum FormatKind {
    ShortDate,
    ShortTime,
    LongDate,
    LongTime,
}

static FORMATS: std::sync::LazyLock<SystemFormats> = std::sync::LazyLock::new(|| {
    let get = |kind, fallback: &str| {
        system_format(kind).map_or_else(|| fallback.to_string(), |f| windows_to_chrono(&f))
    };
    SystemFormats {
        date: get(FormatKind::ShortDate, "%d.%m.%y"),
        time: get(FormatKind::ShortTime, "%H:%M"),
        long_date: get(FormatKind::LongDate, "%A, %B %-d, %Y"),
        long_time: get(FormatKind::LongTime, "%H:%M:%S"),
    }
});

#[cfg(windows)]
fn system_format(kind: FormatKind) -> Option<String> {
    use windows::Win32::Globalization::{
        GetLocaleInfoEx, LOCALE_SLONGDATE, LOCALE_SSHORTDATE, LOCALE_SSHORTTIME, LOCALE_STIMEFORMAT,
    };
    let kind = match kind {
        FormatKind::ShortDate => LOCALE_SSHORTDATE,
        FormatKind::ShortTime => LOCALE_SSHORTTIME,
        FormatKind::LongDate => LOCALE_SLONGDATE,
        FormatKind::LongTime => LOCALE_STIMEFORMAT,
    };
    let mut buffer = [0u16; 128];
    // SAFETY: a null locale name is the user default; the buffer is ours.
    let n = unsafe { GetLocaleInfoEx(windows::core::PCWSTR::null(), kind, Some(&mut buffer)) };
    (n > 1).then(|| String::from_utf16_lossy(&buffer[..n as usize - 1]))
}

#[cfg(not(windows))]
fn system_format(_kind: FormatKind) -> Option<String> {
    None
}

/// `QLocale().decimalPoint()`: the regional settings' decimal separator.
pub fn decimal_point() -> &'static str {
    static POINT: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        #[cfg(windows)]
        {
            use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SDECIMAL};
            let mut buffer = [0u16; 8];
            // SAFETY: a null locale name is the user default; the buffer is ours.
            let n = unsafe {
                GetLocaleInfoEx(
                    windows::core::PCWSTR::null(),
                    LOCALE_SDECIMAL,
                    Some(&mut buffer),
                )
            };
            if n > 1 {
                return String::from_utf16_lossy(&buffer[..n as usize - 1]);
            }
        }
        ".".into()
    });
    &POINT
}

/// `Ui::FormatDurationText`: "m:ss", "h:mm:ss" from an hour.
pub fn duration_text(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// A Windows date/time picture ("M/d/yyyy", "HH:mm", "dd.MM.yy", 'quoted' text) as a
/// `chrono` format.
fn windows_to_chrono(picture: &str) -> String {
    let chars: Vec<char> = picture.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '\'' {
            i += 1;
            while i < chars.len() && chars[i] != '\'' {
                if chars[i] == '%' {
                    out.push('%');
                }
                out.push(chars[i]);
                i += 1;
            }
            i += 1;
            continue;
        }
        let run = chars[i..].iter().take_while(|&&c| c == ch).count();
        let token = match (ch, run) {
            ('d', 1) => "%-d",
            ('d', 2) => "%d",
            ('d', 3) => "%a",
            ('d', _) => "%A",
            ('M', 1) => "%-m",
            ('M', 2) => "%m",
            ('M', 3) => "%b",
            ('M', _) => "%B",
            ('y', 1) => "%-y",
            ('y', 2) => "%y",
            ('y', _) => "%Y",
            ('g', _) => "",
            ('h', 1) => "%-I",
            ('h', _) => "%I",
            ('H', 1) => "%-H",
            ('H', _) => "%H",
            ('m', 1) => "%-M",
            ('m', _) => "%M",
            ('s', 1) => "%-S",
            ('s', _) => "%S",
            ('t', _) => "%p",
            ('%', _) => {
                out.push_str(&"%%".repeat(run));
                i += run;
                continue;
            }
            _ => {
                out.extend(std::iter::repeat_n(ch, run));
                i += run;
                continue;
            }
        };
        out.push_str(token);
        i += run;
    }
    out
}

/// `Ui::FormatDialogsDate`: the time for anything from today or the last 20 hours, the
/// weekday within a week, the date otherwise (short formats of the system locale).
/// The 20 hours are counted at midnight: tdesktop makes a row's text once a day
/// (`ResolveDateText`), so last night's messages keep their time until the day ends.
pub fn dialogs_date(date: i32, now: DateTime<Local>) -> String {
    let Some(t) = local(date) else {
        return String::new();
    };
    let midnight = now.date_naive().and_time(chrono::NaiveTime::MIN);
    let recent = (midnight - t.naive_local()).num_seconds().abs() < 20 * 3600;
    if t.date_naive() == now.date_naive() || recent {
        t.format(&FORMATS.time).to_string()
    } else if (now.date_naive() - t.date_naive()).num_days().abs() < 7 {
        t.format("%a").to_string()
    } else {
        t.format(&FORMATS.date).to_string()
    }
}

/// Message time in a bubble.
pub fn message_time(date: i32) -> String {
    local(date)
        .map(|t| t.format(&FORMATS.time).to_string())
        .unwrap_or_default()
}

/// `langDateTime`, `langDateTimeFull`: "Sep 14 at 12:27" of this year, the month
/// whole with the year for another one.
pub fn date_and_time(date: i32) -> String {
    let Some(t) = local(date) else {
        return String::new();
    };
    let time = t.format(&FORMATS.time);
    let day = if t.year() == Local::now().year() {
        t.format("%b %-d")
    } else {
        t.format("%B %-d, %Y")
    };
    format!("{day} at {time}")
}

/// `FormatDateRelative`: "now", "5 minutes ago", "in 2 days".
fn relative_date(date: i32, now: i32) -> String {
    let delta = i64::from(date) - i64::from(now);
    let abs = delta.abs();
    let (count, unit) = if abs < 1 {
        return "now".into();
    } else if abs < 60 {
        (abs, "second")
    } else if abs < 3600 {
        (abs / 60, "minute")
    } else if abs < 86400 {
        (abs / 3600, "hour")
    } else if abs < 30 * 86400 {
        (abs / 86400, "day")
    } else if abs < 365 * 86400 {
        (abs / (30 * 86400), "month")
    } else {
        (abs / (365 * 86400), "year")
    };
    let plural = if count == 1 { "" } else { "s" };
    if delta > 0 {
        format!("in {count} {unit}{plural}")
    } else {
        format!("{count} {unit}{plural} ago")
    }
}

/// `FormatDateWithFlags`: the date a `messageEntityFormattedDate` shows instead of
/// its text.
pub fn formatted_date(date: i32, flags: DateFlags, now: i32) -> String {
    if flags.relative {
        return relative_date(date, now);
    }
    let Some(t) = local(date) else {
        return String::new();
    };
    let mut parts = Vec::new();
    if flags.day_of_week {
        parts.push(
            t.format(if flags.long_date { "%A" } else { "%a" })
                .to_string(),
        );
    }
    if flags.long_date {
        parts.push(t.format("%B %-d, %Y").to_string());
    } else if flags.short_date {
        parts.push(t.format("%b %-d").to_string());
    }
    if flags.long_time {
        parts.push(t.format(&FORMATS.long_time).to_string());
    } else if flags.short_time {
        parts.push(t.format(&FORMATS.time).to_string());
    }
    if parts.is_empty() {
        format!("{} {}", t.format(&FORMATS.date), t.format(&FORMATS.time))
    } else {
        parts.join(" ")
    }
}

/// The system's short date, and time.
pub fn short_date_and_time(date: i32) -> (String, String) {
    local(date)
        .map(|t| {
            let date = t.format(&FORMATS.date).to_string();
            (date, t.format(&FORMATS.time).to_string())
        })
        .unwrap_or_default()
}

/// A copied message's time: the system's short date and time.
pub fn full_date_time(date: i32) -> String {
    local(date)
        .map(|t| format!("{} {}", t.format(&FORMATS.date), t.format(&FORMATS.time)))
        .unwrap_or_default()
}

/// "Copy Date": the date and time in the system's long formats.
pub fn long_date_time(date: i32) -> String {
    local(date)
        .map(|t| {
            format!(
                "{} {}",
                t.format(&FORMATS.long_date),
                t.format(&FORMATS.long_time)
            )
        })
        .unwrap_or_default()
}

/// `FormatReadDate`: "today at 20:29", "yesterday at 9:05", "Nov 2 at 21:14" (a
/// message menu's forwarded / edited line).
pub fn read_date(date: i32, now: DateTime<Local>) -> String {
    let Some(t) = local(date) else {
        return String::new();
    };
    let time = t.format(&FORMATS.time);
    if t.date_naive() == now.date_naive() {
        format!("today at {time}")
    } else if t.date_naive().succ_opt() == Some(now.date_naive()) {
        format!("yesterday at {time}")
    } else {
        format!("{} at {time}", t.format("%b %-d"))
    }
}

/// The local calendar day of a message (for date dividers).
pub fn day_of(date: i32) -> Option<chrono::NaiveDate> {
    local(date).map(|t| t.date_naive())
}

/// When a local day starts, by the server's clock.
pub fn start_of_day(day: chrono::NaiveDate) -> i32 {
    let offset = SERVER_TIME_OFFSET.load(std::sync::atomic::Ordering::Relaxed);
    let midnight = day.and_time(chrono::NaiveTime::MIN);
    // A day without a midnight (the clock moved over it) starts an hour later.
    let start = Local
        .from_local_datetime(&midnight)
        .earliest()
        .or_else(|| {
            Local
                .from_local_datetime(&(midnight + chrono::Duration::hours(1)))
                .earliest()
        })
        .map_or(0, |t| t.timestamp());
    (start + i64::from(offset)) as i32
}

/// `QLocale().firstDayOfWeek()`: 0 is Monday.
pub fn first_weekday() -> u32 {
    #[cfg(windows)]
    {
        use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_IFIRSTDAYOFWEEK};
        let mut buffer = [0u16; 4];
        // SAFETY: a null locale name is the user default; the buffer is ours.
        let n = unsafe {
            GetLocaleInfoEx(
                windows::core::PCWSTR::null(),
                LOCALE_IFIRSTDAYOFWEEK,
                Some(&mut buffer),
            )
        };
        if n > 1 {
            return (u32::from(buffer[0]).saturating_sub(u32::from(b'0'))).min(6);
        }
    }
    0
}

/// Date divider text (`langDayOfMonthFull`): "November 13", with the year when it is
/// not the current one.
pub fn day_divider(day: chrono::NaiveDate, today: chrono::NaiveDate) -> String {
    if day.year() == today.year() {
        day.format("%B %-d").to_string()
    } else {
        day.format("%B %-d, %Y").to_string()
    }
}

/// `lng_in_dlg_*`: how the chat list (and a bubble, until media is drawn) names media.
pub fn media_label(media: &Media) -> String {
    let or = |text: &str, fallback: &str| {
        if text.is_empty() {
            fallback.to_string()
        } else {
            text.to_string()
        }
    };
    match media {
        Media::Photo => "Photo".into(),
        Media::Video => "Video".into(),
        Media::Gif => "GIF".into(),
        Media::VoiceMessage => "Voice message".into(),
        Media::VideoMessage => "Video message".into(),
        Media::Audio(title) => or(title, "Audio file"),
        Media::Sticker(emoji) => {
            if emoji.is_empty() {
                "Sticker".into()
            } else {
                format!("{emoji} Sticker")
            }
        }
        Media::File(name) => or(name, "File"),
        Media::Contact => "Contact".into(),
        Media::Location => "Location".into(),
        Media::LiveLocation => "Live location".into(),
        Media::Venue(title) => or(title, "Location"),
        Media::Poll(question) => or(question, "Poll"),
        Media::Dice(emoji) => emoji.clone(),
        Media::Game(title) => or(title, "Game"),
        Media::Invoice(title) => or(title, "Invoice"),
        Media::Story => "Story".into(),
        Media::Giveaway { one, results } => match (results, one) {
            (false, true) => "Giveaway Prize",
            (false, false) => "Giveaway Prizes",
            (true, true) => "Winner Selected!",
            (true, false) => "Winners Selected!",
        }
        .into(),
        Media::Paid => "Paid Content".into(),
        Media::Checklist => "Checklist".into(),
        Media::Other => "Unsupported message".into(),
    }
}

/// "A", "A and B", "A, B and C" (`lng_action_add_users_and_last`).
fn join_names(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

/// `prepareChangeCommunity`: the names stand between `*`, bold in the card.
/// `from`: who did it, `None` for the chat itself.
pub fn community_changed(from: Option<&str>, community: Option<&str>, channel: bool) -> String {
    let chat = if channel { "channel" } else { "chat" };
    match (from, community) {
        (Some(from), Some(name)) => format!("*{from}* added this group to the *{name}* community."),
        (None, Some(name)) => format!("This {chat} was added to the *{name}* community."),
        (Some(from), None) => format!("*{from}* removed this group from the community."),
        (None, None) => format!("This {chat} was removed from the community."),
    }
}

/// `lng_action_*`: the text of a service message. `name(id)` resolves user names.
pub fn service_text(
    service: &Service,
    from: &str,
    from_id: Option<i64>,
    out: bool,
    is_channel: bool,
    name: impl Fn(i64) -> String,
) -> String {
    match service {
        Service::ChatCreate { title } => format!("{from} created the group «{title}»"),
        // `lng_action_created_chat` for a supergroup.
        Service::ChannelCreate { .. } if is_channel => "Channel created".into(),
        Service::ChannelCreate { title } => format!("{from} created the group «{title}»"),
        Service::EditTitle { title } if is_channel => format!("Channel renamed to «{title}»"),
        Service::EditTitle { title } => format!("{from} changed group name to «{title}»"),
        Service::EditPhoto if is_channel => "Channel photo updated".into(),
        Service::EditPhoto => format!("{from} updated group photo"),
        Service::DeletePhoto if is_channel => "Channel photo removed".into(),
        Service::DeletePhoto => format!("{from} removed group photo"),
        Service::AddUsers { users } if users.len() == 1 && Some(users[0]) == from_id => {
            format!("{from} joined the group")
        }
        Service::AddUsers { users } => {
            let names: Vec<String> = users.iter().map(|&id| name(id)).collect();
            format!("{from} added {}", join_names(&names))
        }
        Service::DeleteUser { user } if Some(*user) == from_id => format!("{from} left the group"),
        Service::DeleteUser { user } => format!("{from} removed {}", name(*user)),
        Service::JoinedByLink => format!("{from} joined the group via invite link"),
        Service::JoinedByRequest => format!("{from} was accepted to the group"),
        Service::JoinedViaCommunity { .. } => {
            format!("{from} joined the group via a community")
        }
        Service::ChangeCommunity { community: Some(_) } => {
            format!("{from} added this group to a community.")
        }
        Service::ChangeCommunity { community: None } => {
            format!("{from} removed this group from the community.")
        }
        Service::Migrated => "The group was upgraded to a supergroup".into(),
        Service::PinMessage => format!("{from} pinned a message"),
        Service::HistoryClear => "History was cleared".into(),
        Service::Call {
            video,
            missed,
            duration,
        } => {
            let kind = call_title(*video, *missed, out);
            match duration.filter(|d| *d > 0 && !*missed) {
                Some(d) if d >= 60 => format!("{kind} ({} min)", d / 60),
                Some(d) => format!("{kind} ({d} sec)"),
                None => kind.into(),
            }
        }
        // `lng_action_group_call_finished(_group)`.
        Service::GroupCall {
            ended: true,
            duration,
        } => {
            let d = duration_words(duration.unwrap_or(0));
            if is_channel {
                format!("Live stream finished ({d})")
            } else {
                format!("{from} ended the video chat ({d})")
            }
        }
        Service::GroupCall { ended: false, .. } if is_channel => "Live stream started".into(),
        Service::GroupCall { ended: false, .. } => format!("{from} started a video chat"),
        Service::InviteToGroupCall { users } => {
            let names: Vec<String> = users.iter().map(|id| name(*id)).collect();
            format!("{from} invited {} to the video chat", join_names(&names))
        }
        // `lng_action_ttl_*`.
        Service::SetTtl { period: 0 } if is_channel => {
            "Messages in this channel will no longer be automatically deleted".into()
        }
        Service::SetTtl { period: 0 } if out => "You disabled the auto-delete timer".into(),
        Service::SetTtl { period: 0 } => format!("{from} disabled the auto-delete timer"),
        Service::SetTtl { period } if is_channel => format!(
            "Messages in this channel will be automatically deleted after {}",
            ttl_text(*period)
        ),
        Service::SetTtl { period } if out => {
            format!("You set messages to auto-delete in {}", ttl_text(*period))
        }
        Service::SetTtl { period } => {
            format!(
                "{from} set messages to auto-delete in {}",
                ttl_text(*period)
            )
        }
        Service::TopicCreate { title } => format!("The topic \"{title}\" was created"),
        Service::TopicEdit {
            closed: Some(closed),
            ..
        } => {
            if *closed {
                format!("{from} closed the topic")
            } else {
                format!("{from} reopened the topic")
            }
        }
        Service::TopicEdit {
            hidden: Some(hidden),
            ..
        } => if *hidden {
            "Topic hidden"
        } else {
            "Topic unhidden"
        }
        .into(),
        Service::TopicEdit {
            title: Some(title), ..
        } => format!("{from} renamed the topic to \"{title}\""),
        Service::TopicEdit {
            icon_changed: true, ..
        } => format!("{from} changed the topic icon"),
        Service::TopicEdit { .. } => format!("{from} removed the topic icon"),
        Service::Custom { text } => text.clone(),
        Service::BotAllowed { domain: Some(d) } => {
            format!("You allowed this bot to message you when you logged in on {d}.")
        }
        Service::BotAllowed { domain: None } => "You allowed this bot to message you.".into(),
        Service::GameScore { score } => format!("{from} scored {score}"),
        // `lng_action_boost_apply`.
        Service::BoostApply { boosts: 1 } => format!("{from} boosted the group"),
        Service::BoostApply { boosts } => format!("{from} boosted the group {boosts} times"),
        Service::ScreenshotTaken => format!("{from} took a screenshot!"),
        Service::ContactSignUp => format!("{from} joined Telegram"),
        Service::Conference { .. } => "Group call".into(),
        Service::StoryMention => "Story".into(),
        Service::Gift(_) | Service::Action(_) | Service::Other => "Service message".into(),
    }
}

/// `Ui::FormatTTL`: "1 day", "2 weeks", "1 month".
fn ttl_text(seconds: i32) -> String {
    let (n, one, many) = if seconds < 3600 {
        ((seconds / 60).max(1), "minute", "minutes")
    } else if seconds < 86_400 {
        (seconds / 3600, "hour", "hours")
    } else if seconds < 7 * 86_400 {
        (seconds / 86_400, "day", "days")
    } else if seconds < 30 * 86_400 {
        (seconds / (7 * 86_400), "week", "weeks")
    } else if seconds < 365 * 86_400 {
        (seconds / (30 * 86_400), "month", "months")
    } else {
        (seconds / (365 * 86_400), "year", "years")
    };
    count_text(n, one, many)
}

/// `Data::MediaCall::Text`: the call's title.
pub fn call_title(video: bool, missed: bool, out: bool) -> &'static str {
    match (missed, out, video) {
        (true, true, false) => "Cancelled call",
        (true, true, true) => "Cancelled video call",
        (true, false, false) => "Missed call",
        (true, false, true) => "Missed video call",
        (false, true, false) => "Outgoing call",
        (false, true, true) => "Outgoing video call",
        (false, false, false) => "Incoming call",
        (false, false, true) => "Incoming video call",
    }
}

/// `Ui::FormatDurationWords`: "5 min 43 s", "42 seconds".
pub fn duration_words(seconds: i32) -> String {
    if seconds > 59 {
        // `lng_duration_minutes_seconds` of `lng_duration_minsec_*`.
        format!("{} min {} s", seconds / 60, seconds % 60)
    } else if seconds == 1 {
        "1 second".into()
    } else {
        format!("{seconds} seconds")
    }
}

/// `Data::OnlineText`.
/// `Data::IsUserOnline`: online until a moment still ahead.
pub fn is_online(status: Lastseen, now: DateTime<Local>) -> bool {
    matches!(status, Lastseen::Online { until } if local(until).is_some_and(|until| until > now))
}

pub fn lastseen_text(status: Lastseen, now: DateTime<Local>) -> String {
    let was = match status {
        Lastseen::Online { until } if local(until).is_some_and(|until| until > now) => {
            return "online".into();
        }
        Lastseen::Online { until } => until,
        Lastseen::Offline { was } => was,
        Lastseen::Recently => return "last seen recently".into(),
        Lastseen::WithinWeek => return "last seen within a week".into(),
        Lastseen::WithinMonth => return "last seen within a month".into(),
        Lastseen::LongAgo => return "last seen a long time ago".into(),
    };
    let Some(t) = local(was) else {
        return "last seen a long time ago".into();
    };
    let ago = (now - t).num_seconds().max(0);
    if ago < 60 {
        "last seen just now".into()
    } else if ago < 3600 {
        let m = ago / 60;
        format!("last seen {m} minute{} ago", if m == 1 { "" } else { "s" })
    } else if ago < 12 * 3600 {
        let h = ago / 3600;
        format!("last seen {h} hour{} ago", if h == 1 { "" } else { "s" })
    } else if t.date_naive() == now.date_naive() {
        format!("last seen today at {}", t.format(&FORMATS.time))
    } else if now.date_naive().pred_opt() == Some(t.date_naive()) {
        format!("last seen yesterday at {}", t.format(&FORMATS.time))
    } else {
        format!("last seen {}", t.format(&FORMATS.date))
    }
}

/// "1 member", "1,234 members" (`lng_chat_status_members` with `count_decimal`:
/// grouped digits, `%L1`).
pub fn count_text(count: i32, one: &str, many: &str) -> String {
    let word = if count == 1 { one } else { many };
    format!("{} {word}", count_decimal(count))
}

/// `Lang::FormatCountDecimal`: "185,684".
pub fn count_decimal(count: i32) -> String {
    let digits = count.to_string();
    let mut grouped = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(c);
    }
    grouped
}

/// `Lang::FormatCountToShort`: "987", "9999", then "12.3K", "1.2M", "1B" (rounded
/// down to a tenth, ".0" left out). Views are at least 1.
pub fn count_short(count: i32) -> String {
    let n = i64::from(count).max(1);
    let shorten = |divider: i64, multiplier: char| {
        let rounded = n / (divider / 10);
        if rounded % 10 != 0 {
            format!("{}.{}{multiplier}", rounded / 10, rounded % 10)
        } else {
            format!("{}{multiplier}", rounded / 10)
        }
    };
    if n >= 1_000_000_000 {
        shorten(1_000_000_000, 'B')
    } else if n >= 1_000_000 {
        shorten(1_000_000, 'M')
    } else if n >= 10_000 {
        shorten(1_000, 'K')
    } else {
        n.to_string()
    }
}

/// `Ui::FormatMuteForTiny`: how long a chat stays muted, "45m", "8h", "3d", "2w",
/// "5m" (months), "1y"; nothing for a minute or less, or for longer than a year
/// (muted forever).
pub fn mute_for_tiny(seconds: i64) -> String {
    let sec = seconds as f64;
    let n = |div: f64| (sec / div).round() as i64;
    if sec <= 60. {
        String::new()
    } else if sec <= 60. * 59. {
        format!("{}m", n(60.))
    } else if sec <= 3600. * 23. {
        format!("{}h", n(3600.))
    } else if sec <= 86400. * 6. {
        format!("{}d", n(86400.))
    } else if sec <= 86400. * 7. * 3. {
        format!("{}w", n(86400. * 7.))
    } else if sec <= 86400. * 31. * 11. {
        format!("{}m", n(86400. * 31.))
    } else if sec <= 86400. * 366. {
        format!("{}y", n(86400. * 365.))
    } else {
        String::new()
    }
}

/// The comments button's text: `lng_comments_open_count` or `lng_comments_open_none`.
pub fn comments_text(count: i32) -> String {
    if count > 0 {
        count_text(count, "comment", "comments")
    } else {
        "Leave a comment".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mute_times_like_tdesktop() {
        assert_eq!(mute_for_tiny(30), "");
        assert_eq!(mute_for_tiny(45 * 60), "45m");
        assert_eq!(mute_for_tiny(8 * 3600), "8h");
        assert_eq!(mute_for_tiny(3 * 86400), "3d");
        assert_eq!(mute_for_tiny(i64::from(i32::MAX)), "");
    }

    #[test]
    fn short_counts_like_tdesktop() {
        assert_eq!(count_short(987), "987");
        assert_eq!(count_short(9_999), "9999");
        assert_eq!(count_short(12_345), "12.3K");
        assert_eq!(count_short(20_000), "20K");
        assert_eq!(count_short(1_234_567), "1.2M");
        assert_eq!(count_short(0), "1");
    }

    #[test]
    fn relative_dates_like_tdesktop() {
        assert_eq!(relative_date(100, 100), "now");
        assert_eq!(relative_date(100, 101), "1 second ago");
        assert_eq!(relative_date(100 + 7200, 100), "in 2 hours");
        assert_eq!(relative_date(100, 100 + 3 * 86400), "3 days ago");
    }

    fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(y, mo, d, h, mi, 0).single().unwrap()
    }

    #[test]
    fn dialogs_date_like_tdesktop() {
        let now = at(2026, 11, 15, 2, 11);
        // Yesterday 23:27 is within 20 hours: a time, not "Sat".
        assert_eq!(
            dialogs_date(at(2026, 11, 14, 23, 27).timestamp() as i32, now),
            at(2026, 11, 14, 23, 27).format(&FORMATS.time).to_string()
        );
        // The same in the evening: the day has not changed since.
        assert_eq!(
            dialogs_date(
                at(2026, 11, 14, 23, 27).timestamp() as i32,
                at(2026, 11, 15, 23, 50)
            ),
            at(2026, 11, 14, 23, 27).format(&FORMATS.time).to_string()
        );
        // 21 hours before midnight: the weekday.
        assert_eq!(
            dialogs_date(at(2026, 11, 14, 3, 0).timestamp() as i32, now),
            "Sat"
        );
        assert_eq!(
            dialogs_date(at(2026, 11, 1, 5, 0).timestamp() as i32, now),
            at(2026, 11, 1, 5, 0).format(&FORMATS.date).to_string()
        );
    }

    #[test]
    fn windows_formats_convert() {
        let t = at(2023, 12, 6, 7, 5);
        let f = |p: &str| t.format(&windows_to_chrono(p)).to_string();
        assert_eq!(f("M/d/yyyy"), "12/6/2023");
        assert_eq!(f("dd.MM.yy"), "06.12.23");
        assert_eq!(f("yyyy-MM-dd"), "2023-12-06");
        assert_eq!(f("HH:mm"), "07:05");
        assert_eq!(f("h:mm tt"), "7:05 AM");
        assert_eq!(f("d 'de' MMMM"), "6 de December");
    }

    #[test]
    fn dividers_and_counts() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 11, 15).unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 11, 3).unwrap();
        assert_eq!(day_divider(day, today), "November 3");
        let old = chrono::NaiveDate::from_ymd_opt(2025, 1, 9).unwrap();
        assert_eq!(day_divider(old, today), "January 9, 2025");
        assert_eq!(count_text(906, "member", "members"), "906 members");
        assert_eq!(count_text(1, "member", "members"), "1 member");
        assert_eq!(count_text(1234, "member", "members"), "1,234 members");
        assert_eq!(
            count_text(25_400, "subscriber", "subscribers"),
            "25,400 subscribers"
        );
    }

    #[test]
    fn services_and_statuses() {
        let names = |id: i64| format!("U{id}");
        let add = Service::AddUsers {
            users: vec![2, 3, 4],
        };
        assert_eq!(
            service_text(&add, "Ann", Some(1), false, false, names),
            "Ann added U2, U3 and U4"
        );
        let join = Service::AddUsers { users: vec![1] };
        assert_eq!(
            service_text(&join, "Ann", Some(1), false, false, names),
            "Ann joined the group"
        );
        let now = at(2026, 11, 15, 12, 0);
        let five_min = now.timestamp() as i32 - 300;
        assert_eq!(
            lastseen_text(Lastseen::Offline { was: five_min }, now),
            "last seen 5 minutes ago"
        );
        assert_eq!(lastseen_text(Lastseen::Recently, now), "last seen recently");
        let future = now.timestamp() as i32 + 60;
        assert_eq!(
            lastseen_text(Lastseen::Online { until: future }, now),
            "online"
        );
    }
}
