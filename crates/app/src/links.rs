//! Which links ask "Open this link?" first (tdesktop's `HiddenUrlClickHandler`,
//! lib_ui's `UrlClickHandler::SuspiciousRanges`): those whose text may not be
//! their address, unless they lead to Telegram's own sites.

use std::ops::Range;

use unicode_script::{Script, UnicodeScript};

/// `DefaultWhitelistedDomains`.
const WHITELIST: [&str; 9] = [
    "telegram.dog",
    "telegram.me",
    "telegram.org",
    "t.me",
    "telegra.ph",
    "te.legra.ph",
    "graph.org",
    "telesco.pe",
    "fragment.com",
];
/// `RequiresConfirmationAfterIvFallback`: articles without an instant view.
const ARTICLES: [&str; 3] = ["telegra.ph", "te.legra.ph", "graph.org"];

/// `File::IsUrlSchemeAllowed`: nothing else is opened (a "file:" link could run
/// a program).
const SCHEMES: [&str; 9] = [
    "http", "https", "ftp", "itmss", "mailto", "tel", "tg", "ton", "tonsite",
];

pub fn allowed(url: &str) -> bool {
    scheme_of(url).is_none_or(|s| SCHEMES.contains(&s.to_ascii_lowercase().as_str()))
}

fn scheme_of(url: &str) -> Option<&str> {
    let (scheme, _) = url.split_once(':')?;
    let good = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-".contains(c));
    // "localhost:80", "site.com:80/page": a port, not a scheme.
    let port = url[scheme.len() + 1..].starts_with(|c: char| c.is_ascii_digit());
    (good && !port).then_some(scheme)
}

/// The address to open: one without a scheme gets http (`QUrl::fromUserInput`).
pub fn with_scheme(url: &str) -> String {
    if scheme_of(url).is_some() {
        url.to_string()
    } else {
        format!("http://{url}")
    }
}

/// Where the host is in `url`.
fn host_range(url: &str) -> Option<Range<usize>> {
    let start = url.find("://")? + 3;
    let end = url[start..]
        .find(['/', '?', '#'])
        .map_or(url.len(), |n| start + n);
    let start = url[start..end].rfind('@').map_or(start, |n| start + n + 1);
    let end = url[start..end]
        .rfind(':')
        .filter(|n| url[start + n + 1..end].bytes().all(|b| b.is_ascii_digit()))
        .map_or(end, |n| start + n);
    (start < end).then_some(start..end)
}

fn in_domains(host: &str, domains: &[&str]) -> bool {
    let host = host.to_ascii_lowercase();
    domains.iter().any(|d| {
        host.strip_suffix(d)
            .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    })
}

/// `HiddenUrlRequiresConfirmation` for a link that doesn't show its address.
/// (Telegram's own short links never ask: tdesktop opens them itself.)
pub fn hidden_asks(url: &str) -> bool {
    let url = with_scheme(url);
    // Telegram's own links open here.
    if url
        .get(..5)
        .is_some_and(|s| s.eq_ignore_ascii_case("tg://"))
    {
        return false;
    }
    let web = scheme_of(&url)
        .is_some_and(|s| s.eq_ignore_ascii_case("https") || s.eq_ignore_ascii_case("http"));
    let host = host_range(&url).map_or("", |r| &url[r]);
    !web || !in_domains(host, &WHITELIST) || in_domains(host, &ARTICLES)
}

/// A link that shows its address asks only when that address may deceive
/// (`UiIntegration::createLinkHandler`): letters of another alphabet, or
/// another scheme than the web's.
pub fn shown_asks(url: &str) -> bool {
    let scheme = scheme_of(url).map(str::to_ascii_lowercase);
    let known = scheme.is_none_or(|s| s != "mailto" && s != "tel" && SCHEMES.contains(&s.as_str()));
    !known || !suspicious_ranges(url).is_empty()
}

/// `previewOfHiddenUrl`: no link in the text shows the preview's address.
pub fn preview_hidden<'a>(url: &str, mut shown: impl Iterator<Item = &'a str>) -> bool {
    let simplify = |url: &str| {
        let url = url.to_lowercase();
        let url = url.strip_suffix('/').unwrap_or(&url);
        let url = (url.strip_prefix("http://"))
            .or_else(|| url.strip_prefix("https://"))
            .unwrap_or(url);
        url.to_string()
    };
    let simple = simplify(url);
    !shown.any(|link| simplify(link) == simple)
}

/// `Script_Common` for a label without letters, `None` if mixed.
fn label_script(label: &str) -> Option<Script> {
    let mut result = Script::Common;
    for ch in label.chars() {
        if ch.is_ascii_digit() || ch == '-' {
            continue;
        }
        let script = ch.script();
        if matches!(script, Script::Common | Script::Inherited | Script::Unknown)
            || (result != Script::Common && result != script)
        {
            return None;
        }
        result = script;
    }
    Some(result)
}

/// `UrlClickHandler::SuspiciousRanges`: characters of the domain from another
/// alphabet than its zone's.
pub fn suspicious_ranges(url: &str) -> Vec<Range<usize>> {
    let start = scheme_of(url)
        .filter(|s| {
            let s = s.to_ascii_lowercase();
            matches!(s.as_str(), "http" | "https" | "ftp" | "sftp")
        })
        .filter(|s| url[s.len()..].starts_with("://"))
        .map_or(0, |s| s.len() + 3);
    let end = url[start..]
        .find(['/', '#', ':', '?'])
        .map_or(url.len(), |n| start + n);
    let domain = &url[start..end];
    if domain.is_empty() {
        return Vec::new();
    }
    let zone = domain.rsplit('.').next().unwrap_or(domain);
    let latin_zone =
        domain.contains('.') && !zone.is_empty() && zone.bytes().all(|b| b.is_ascii_alphabetic());
    if !latin_zone && domain.is_ascii() {
        return Vec::new();
    }
    let script = if latin_zone {
        Some(Script::Latin)
    } else {
        label_script(zone)
    };
    let ascii_only = matches!(script, None | Some(Script::Latin | Script::Common));
    let plain = |ch: char| ch.is_ascii_digit() || ch == '-';
    let mut result: Vec<Range<usize>> = Vec::new();
    let mut at = start;
    for label in domain.split('.') {
        let label_at = at;
        at += label.len() + 1;
        if !ascii_only
            && label
                .chars()
                .all(|ch| plain(ch) || ch.is_ascii_alphabetic())
        {
            continue;
        }
        for (i, ch) in label.char_indices() {
            let allowed = plain(ch)
                || if ascii_only {
                    ch.is_ascii_alphabetic()
                } else {
                    Some(ch.script()) == script
                };
            if allowed {
                continue;
            }
            let range = label_at + i..label_at + i + ch.len_utf8();
            match result.last_mut() {
                Some(last) if last.end == range.start => last.end = range.end,
                _ => result.push(range),
            }
        }
    }
    result
}

/// The box's text: the address with its host readable, and what is bold in it:
/// the suspicious characters, else the domain without "www.".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub text: String,
    pub bold: Vec<Range<usize>>,
    pub suspicious: bool,
}

pub fn shown(url: &str) -> Shown {
    let mut text = with_scheme(url);
    // `DisplayUrlWithUnicodeHost`.
    if let Some(range) = host_range(&text) {
        let (host, result) = idna::domain_to_unicode(&text[range.clone()]);
        if result.is_ok() {
            text.replace_range(range, &host);
        }
    }
    let suspicious = suspicious_ranges(&text);
    if !suspicious.is_empty() {
        return Shown {
            text,
            bold: suspicious,
            suspicious: true,
        };
    }
    let bold = host_range(&text)
        .map(|r| {
            let www = text[r.clone()].starts_with("www.");
            if www { r.start + 4..r.end } else { r }
        })
        .filter(|r| !r.is_empty());
    Shown {
        bold: bold.into_iter().collect(),
        text,
        suspicious: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_links_ask() {
        assert!(hidden_asks("https://example.com/page"));
        assert!(hidden_asks("example.com"));
        assert!(hidden_asks("https://nott.me/x"));
        assert!(hidden_asks("https://t.me.evil.com/x"));
        assert!(hidden_asks("https://t.me@evil.com/x"));
        assert!(hidden_asks("mailto:a@b.c"));
        assert!(!hidden_asks("https://core.telegram.org/api"));
        assert!(!hidden_asks("https://T.me/durov"));
        // Articles have no instant view here.
        assert!(hidden_asks("https://telegra.ph/x"));
    }

    #[test]
    fn shown_links_ask_when_suspicious() {
        assert!(!shown_asks("https://example.com"));
        assert!(!shown_asks("example.com:8080/x"));
        assert!(!shown_asks("https://президент.рф/x"));
        // A Cyrillic letter among Latin ones.
        assert!(shown_asks("https://gооgle.com"));
        assert!(shown_asks("skype:someone"));
        assert!(!shown_asks("tg://join?invite=x"));
        assert!(!hidden_asks("tg://join?invite=x"));
        assert!(!allowed("file:///C:/Windows/notepad.exe"));
        assert!(allowed("example.com:80") && allowed("HTTPS://a.b"));
    }

    #[test]
    fn box_shows_the_domain() {
        let s = shown("https://www.example.com:80/a?b=https://c.d");
        assert_eq!(&s.text[s.bold[0].clone()], "example.com");
        let s = shown("https://xn--e1afmkfd.com/x");
        assert!(s.suspicious);
        assert_eq!(&s.text[s.bold[0].clone()], "пример");
        assert!(!shown("https://xn--e1afmkfd.xn--p1ai").suspicious);
    }

    #[test]
    fn previews_of_hidden_links() {
        assert!(!preview_hidden("https://a.b/c", ["A.b/c/"].into_iter()));
        assert!(preview_hidden("https://a.b/c", ["https://a.b"].into_iter()));
        assert!(preview_hidden("https://a.b/c", [].into_iter()));
    }
}
