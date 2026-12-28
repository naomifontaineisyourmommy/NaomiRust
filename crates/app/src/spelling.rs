//! Spell checking of the message field: Windows' own checker, as tdesktop's
//! `Platform::Spellchecker` (`spellcheck_win.cpp`). The checkers are COM
//! objects of one thread; everything here is asked for through it.

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::{LazyLock, Mutex};

use tokio::sync::oneshot;
use unicode_script::{Script, UnicodeScript};

/// `kMaxWordSize`, `kMaxSuggestions`.
const MAX_WORD: usize = 99;
const MAX_SUGGESTIONS: usize = 5;
/// `kChunk`: how much is checked at once (UTF-16).
const CHUNK: usize = 5000;

/// The words added with "Add to Dictionary": the system can't tell which are
/// ours (`ThirdParty::IsWordInDictionary`).
static OWN: LazyLock<Mutex<BTreeSet<String>>> = LazyLock::new(|| {
    let text = std::fs::read_to_string(own_path()).unwrap_or_default();
    Mutex::new(text.lines().map(str::to_string).collect())
});

fn own_path() -> std::path::PathBuf {
    crate::data_dir().join(if crate::device_settings::demo() {
        "spelling-demo.txt"
    } else {
        "spelling.txt"
    })
}

fn change_own(change: impl FnOnce(&mut BTreeSet<String>)) {
    let mut own = OWN.lock().unwrap_or_else(|e| e.into_inner());
    change(&mut own);
    let text: String = own.iter().flat_map(|w| [w.as_str(), "\n"]).collect();
    if let Err(e) = tdr_api::write_atomic(&own_path(), text.as_bytes()) {
        tracing::warn!("spelling words not saved: {e}");
    }
}

pub fn in_dictionary(word: &str) -> bool {
    (OWN.lock().unwrap_or_else(|e| e.into_inner())).contains(word)
}

/// What the system says of a word, for the menu.
pub struct Lookup {
    pub correct: bool,
    pub suggestions: Vec<String>,
}

/// The misspelled words of `text` (byte ranges).
pub fn check(text: String) -> oneshot::Receiver<Vec<Range<usize>>> {
    let (tx, rx) = oneshot::channel();
    platform::post(Box::new(move |checker| {
        let _ = tx.send(checker.misspelled(&text));
    }));
    rx
}

pub fn look_up(word: String) -> oneshot::Receiver<Lookup> {
    let (tx, rx) = oneshot::channel();
    platform::post(Box::new(move |checker| {
        let correct = checker.misspelled(&word).is_empty();
        let _ = tx.send(Lookup {
            correct,
            suggestions: if correct {
                Vec::new()
            } else {
                checker.suggestions(&word)
            },
        });
    }));
    rx
}

pub fn add(word: String) {
    change_own(|own| {
        own.insert(word.clone());
    });
    platform::post(Box::new(move |checker| checker.add(&word)));
}

pub fn remove(word: String) {
    change_own(|own| {
        own.remove(&word);
    });
    platform::post(Box::new(move |checker| checker.remove(&word)));
}

pub fn ignore(word: String) {
    platform::post(Box::new(move |checker| checker.ignore(&word)));
}

/// U+2019 becomes a plain apostrophe: "don’t" is one word (`NormalizeApostrophes`).
fn normalized(text: &str) -> String {
    text.replace('\u{2019}', "'")
}

/// The scripts whose languages have no words to check are left out
/// (`LocaleToScriptCode`, `kUnspellcheckableScripts`).
#[cfg_attr(not(windows), allow(dead_code))]
fn script_of_language(tag: &str) -> Option<Script> {
    let lang = tag.split(['-', '_']).next().unwrap_or(tag);
    Some(match lang {
        "ab" | "ady" | "av" | "ba" | "be" | "bg" | "ce" | "inh" | "kbd" | "kk" | "krc" | "kum"
        | "ky" | "lez" | "mdf" | "mk" | "mn" | "myv" | "os" | "ru" | "sah" | "sr" | "tg" | "tt"
        | "tyv" | "udm" | "uk" | "uz" => Script::Cyrillic,
        "ar" | "azb" | "ckb" | "fa" | "ks" | "ku" | "lrc" | "mzn" | "prs" | "ps" | "sd" | "ug"
        | "ur" => Script::Arabic,
        "am" | "ti" => Script::Ethiopic,
        "as" | "bn" => Script::Bengali,
        "bo" | "dz" => Script::Tibetan,
        "dv" => Script::Thaana,
        "el" => Script::Greek,
        "gu" => Script::Gujarati,
        "he" => Script::Hebrew,
        "hi" | "kok" | "mai" | "mr" | "ne" | "sa" => Script::Devanagari,
        "hy" => Script::Armenian,
        "ka" => Script::Georgian,
        "km" => Script::Khmer,
        "kn" => Script::Kannada,
        "ko" => Script::Hangul,
        "lo" => Script::Lao,
        "ml" => Script::Malayalam,
        "my" => Script::Myanmar,
        "or" => Script::Oriya,
        "pa" => Script::Gurmukhi,
        "si" => Script::Sinhala,
        "ta" => Script::Tamil,
        "te" => Script::Telugu,
        "th" => Script::Thai,
        "ja" | "zh" => return None,
        _ => Script::Latin,
    })
}

/// `IsWordSkippable`: too long, of a script without a dictionary, or not of
/// one script (digits, mixed letters).
#[cfg_attr(not(windows), allow(dead_code))]
fn skippable(word: &str, scripts: &[Script]) -> bool {
    /// `kAcuteAccentChars`.
    const ACCENTS: [char; 8] = [
        '\u{301}', '\u{341}', '\u{2ca}', '\u{30b}', '\u{2dd}', '\u{2f6}', '\u{317}', '\u{2cf}',
    ];
    if word.encode_utf16().count() > MAX_WORD {
        return true;
    }
    let script = (word.chars().find(|c| c.is_alphabetic())).map_or(Script::Common, |c| c.script());
    !scripts.contains(&script)
        || word
            .chars()
            .any(|c| c.script() != script && !ACCENTS.contains(&c) && !"'\u{2019}_".contains(c))
}

/// Links, mentions, hashtags and commands (`kSkippableFlags`): their words are
/// not checked.
pub fn entities(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut at = 0;
    for token in text.split_inclusive(char::is_whitespace) {
        let start = at;
        at += token.len();
        let lead = token.len() - token.trim_start_matches(['(', '"', '\'', '«', '[']).len();
        let word = token[lead..].trim_end();
        let named = |mark: char| {
            word.strip_prefix(mark)
                .and_then(|rest| rest.chars().next())
                .is_some_and(char::is_alphanumeric)
        };
        if named('@') || named('#') || named('/') || word.contains("://") || is_domain(word) {
            out.push(start + lead..start + lead + word.len());
        }
    }
    out
}

/// `example.com/page`, `user@example.com`.
fn is_domain(word: &str) -> bool {
    let host = word.split(['/', '?', ':']).next().unwrap_or(word);
    let host = host.trim_end_matches(['.', ',', '!', ')', '"', '\'', '»', ']', ';']);
    let host = host.rsplit('@').next().unwrap_or(host);
    let Some((name, zone)) = host.rsplit_once('.') else {
        return false;
    };
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
        && (2..=10).contains(&zone.len())
        && zone.chars().all(|c| c.is_ascii_lowercase())
}

/// Byte offsets of UTF-16 ranges.
#[cfg_attr(not(windows), allow(dead_code))]
fn to_bytes(text: &str, ranges: &[(usize, usize)]) -> Vec<Range<usize>> {
    let mut offsets = Vec::with_capacity(text.len() + 1);
    for (i, c) in text.char_indices() {
        offsets.extend(std::iter::repeat_n(i, c.len_utf16()));
    }
    offsets.push(text.len());
    (ranges.iter())
        .filter_map(|&(start, len)| Some(*offsets.get(start)?..*offsets.get(start + len)?))
        .filter(|r| !r.is_empty())
        .collect()
}

#[cfg(windows)]
mod platform {
    use std::sync::{OnceLock, mpsc};

    use super::*;
    use windows::Win32::Globalization::{
        CORRECTIVE_ACTION_GET_SUGGESTIONS, CORRECTIVE_ACTION_REPLACE, GetUserDefaultLocaleName,
        GetUserPreferredUILanguages, ISpellChecker, ISpellChecker2, ISpellCheckerFactory,
        SpellCheckerFactory,
    };
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, COINIT_DISABLE_OLE1DDE, COINIT_MULTITHREADED,
        CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    };
    use windows::core::{HSTRING, Interface, PWSTR};

    type Task = Box<dyn FnOnce(&Checker) + Send>;

    pub fn post(task: Task) {
        static TASKS: OnceLock<mpsc::Sender<Task>> = OnceLock::new();
        let tasks = TASKS.get_or_init(|| {
            let (tx, rx) = mpsc::channel::<Task>();
            let run = move || {
                // SAFETY: the thread's own COM apartment, for all its life.
                let _ =
                    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED | COINIT_DISABLE_OLE1DDE) };
                let checker = Checker::new();
                for task in rx {
                    task(&checker);
                }
            };
            let thread = std::thread::Builder::new().name("spelling".into());
            if let Err(e) = thread.spawn(run) {
                tracing::warn!("no spelling thread: {e}");
            }
            tx
        });
        let _ = tasks.send(task);
    }

    /// `WindowsSpellChecker`.
    pub struct Checker {
        /// By language.
        checkers: Vec<(String, ISpellChecker)>,
        scripts: Vec<Script>,
    }

    /// The system's language and those Windows keeps user words of
    /// (`SystemLanguages`).
    fn languages() -> Vec<String> {
        let mut out = Vec::new();
        let mut name = [0u16; 85];
        // SAFETY: writes at most the buffer's length.
        let len = unsafe { GetUserDefaultLocaleName(&mut name) };
        if len > 1 {
            out.push(String::from_utf16_lossy(&name[..len as usize - 1]));
        }
        let dir = std::env::var_os("APPDATA").map(|d| {
            std::path::PathBuf::from(d)
                .join("Microsoft")
                .join("Spelling")
        });
        match dir.and_then(|d| std::fs::read_dir(d).ok()) {
            Some(entries) => out.extend(
                entries
                    .flatten()
                    .filter(|e| e.path().is_dir())
                    .map(|e| e.file_name().to_string_lossy().into_owned()),
            ),
            None => out.extend(ui_languages()),
        }
        let mut seen = std::collections::HashSet::new();
        out.retain(|l| seen.insert(l.to_lowercase()));
        out
    }

    fn ui_languages() -> Vec<String> {
        const MUI_LANGUAGE_NAME: u32 = 8;
        let (mut count, mut size) = (0, 0);
        // SAFETY: the first call tells the size, the second fills a buffer of it.
        unsafe {
            let _ = GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut size);
            let mut buffer = vec![0u16; size as usize];
            let to = Some(PWSTR(buffer.as_mut_ptr()));
            if size == 0
                || GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, to, &mut size)
                    .is_err()
            {
                return Vec::new();
            }
            buffer
                .split(|c| *c == 0)
                .filter(|s| !s.is_empty())
                .map(String::from_utf16_lossy)
                .collect()
        }
    }

    /// Persian checked by `ComprehensiveCheck` has bugs (`IsPersianLanguage`).
    fn persian(language: &str) -> bool {
        language.starts_with("fa")
    }

    impl Checker {
        fn new() -> Self {
            let mut checkers = Vec::new();
            // SAFETY: COM is initialized on this thread, the only one that uses
            // the checkers.
            let factory: Option<ISpellCheckerFactory> = unsafe {
                CoCreateInstance(
                    &SpellCheckerFactory,
                    None,
                    CLSCTX_INPROC_SERVER | CLSCTX_LOCAL_SERVER,
                )
            }
            .ok();
            if let Some(factory) = factory {
                for language in languages() {
                    let tag = HSTRING::from(language.as_str());
                    // SAFETY: as above.
                    let checker = unsafe {
                        (factory.IsSupported(&tag))
                            .is_ok_and(|yes| yes.as_bool())
                            .then(|| factory.CreateSpellChecker(&tag).ok())
                            .flatten()
                    };
                    checkers.extend(checker.map(|c| (language, c)));
                }
            }
            let scripts = (checkers.iter())
                .filter_map(|(l, _)| script_of_language(l))
                .collect();
            Self { checkers, scripts }
        }

        /// One language's mistakes: starts and lengths in UTF-16.
        fn mistakes(
            language: &str,
            checker: &ISpellChecker,
            text: &HSTRING,
        ) -> Option<Vec<(usize, usize)>> {
            let mut out = Vec::new();
            // SAFETY: called on the checkers' thread, `error` is read after a
            // successful `Next` only.
            unsafe {
                let errors = if persian(language) {
                    checker.Check(text)
                } else {
                    checker.ComprehensiveCheck(text)
                }
                .ok()?;
                loop {
                    let mut error = None;
                    // `S_FALSE`: no more.
                    if errors.Next(&mut error).0 != 0 {
                        break;
                    }
                    let Some(error) = error else { break };
                    let wrong = error.CorrectiveAction().is_ok_and(|a| {
                        a == CORRECTIVE_ACTION_GET_SUGGESTIONS || a == CORRECTIVE_ACTION_REPLACE
                    });
                    if let (true, Ok(start), Ok(len)) = (wrong, error.StartIndex(), error.Length())
                    {
                        out.push((start as usize, len as usize));
                    }
                }
            }
            Some(out)
        }

        /// A checker takes other languages' words for mistakes: only the words
        /// wrong in every language are (`checkSpellingText`).
        pub fn misspelled(&self, text: &str) -> Vec<Range<usize>> {
            let plain = normalized(text);
            let units: Vec<u16> = plain.encode_utf16().collect();
            let mut found = Vec::new();
            let mut from = 0;
            while from < units.len() {
                let mut till = (from + CHUNK).min(units.len());
                if till < units.len() {
                    // Not in the middle of a word.
                    let lowest = till.saturating_sub(MAX_WORD).max(from + 1);
                    let space = (lowest..=till).rev().find(|&n| {
                        char::from_u32(u32::from(units[n - 1]))
                            .is_some_and(|c| !c.is_alphanumeric())
                    });
                    till = space.unwrap_or(till);
                }
                let chunk = HSTRING::from_wide(&units[from..till]);
                let mut wrong: Option<Vec<(usize, usize)>> = None;
                for (language, checker) in &self.checkers {
                    let Some(mistakes) = Self::mistakes(language, checker, &chunk) else {
                        continue;
                    };
                    let both = match wrong {
                        Some(was) => mistakes.into_iter().filter(|m| was.contains(m)).collect(),
                        None => mistakes,
                    };
                    let done = both.is_empty();
                    wrong = Some(both);
                    if done {
                        break;
                    }
                }
                found.extend(
                    wrong
                        .into_iter()
                        .flatten()
                        .map(|(at, len)| (at + from, len)),
                );
                from = till;
            }
            // Both apostrophes are one UTF-16 unit: the places are the same.
            let mut out = to_bytes(text, &found);
            out.retain(|r| !skippable(&text[r.clone()], &self.scripts));
            out
        }

        pub fn suggestions(&self, word: &str) -> Vec<String> {
            let word = HSTRING::from(normalized(word));
            let mut out = Vec::new();
            for (language, checker) in &self.checkers {
                if persian(language) {
                    continue;
                }
                // SAFETY: on the checkers' thread; every string is freed once.
                unsafe {
                    let Ok(list) = checker.Suggest(&word) else {
                        continue;
                    };
                    loop {
                        let mut next = [PWSTR::null()];
                        if list.Next(&mut next, None).0 != 0 || next[0].is_null() {
                            break;
                        }
                        let guess = next[0].to_string().unwrap_or_default();
                        CoTaskMemFree(Some(next[0].0 as *const _));
                        if !guess.is_empty() {
                            out.push(guess);
                            if out.len() == MAX_SUGGESTIONS {
                                return out;
                            }
                        }
                    }
                }
            }
            out
        }

        pub fn add(&self, word: &str) {
            let word = HSTRING::from(normalized(word));
            for (_, checker) in &self.checkers {
                // SAFETY: on the checkers' thread.
                let _ = unsafe { checker.Add(&word) };
            }
        }

        pub fn remove(&self, word: &str) {
            let word = HSTRING::from(normalized(word));
            for (_, checker) in &self.checkers {
                if let Ok(checker) = checker.cast::<ISpellChecker2>() {
                    // SAFETY: on the checkers' thread.
                    let _ = unsafe { checker.Remove(&word) };
                }
            }
        }

        pub fn ignore(&self, word: &str) {
            let word = HSTRING::from(normalized(word));
            for (_, checker) in &self.checkers {
                // SAFETY: on the checkers' thread.
                let _ = unsafe { checker.Ignore(&word) };
            }
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    /// No checker yet: tdesktop has Hunspell on Linux and the system's on macOS.
    pub struct Checker;

    pub fn post(task: Box<dyn FnOnce(&Checker) + Send>) {
        task(&Checker);
    }

    impl Checker {
        pub fn misspelled(&self, _: &str) -> Vec<Range<usize>> {
            Vec::new()
        }

        pub fn suggestions(&self, word: &str) -> Vec<String> {
            let _ = (normalized(word), MAX_SUGGESTIONS, CHUNK);
            Vec::new()
        }

        pub fn add(&self, _: &str) {}

        pub fn remove(&self, _: &str) {}

        pub fn ignore(&self, _: &str) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_words_of_known_scripts_are_checked() {
        let both = [Script::Latin, Script::Cyrillic];
        assert!(!skippable("wrold", &both));
        assert!(!skippable("don\u{2019}t", &both));
        assert!(!skippable("слово", &both));
        assert!(skippable("слово", &[Script::Latin]));
        assert!(skippable("abc123", &both));
        assert!(skippable("cловo", &both));
        assert!(skippable(&"a".repeat(100), &both));
        assert_eq!(script_of_language("ru-RU"), Some(Script::Cyrillic));
        assert_eq!(script_of_language("en"), Some(Script::Latin));
        assert_eq!(script_of_language("ja-JP"), None);
    }

    #[test]
    fn links_and_names_are_not_checked() {
        let text = "Ask @durov on t.me/durov, (https://a.b/c) #tdlib /start me@mail.com end.Then";
        let found: Vec<&str> = entities(text).into_iter().map(|r| &text[r]).collect();
        assert_eq!(
            found,
            [
                "@durov",
                "t.me/durov,",
                "https://a.b/c)",
                "#tdlib",
                "/start",
                "me@mail.com"
            ]
        );
    }

    #[test]
    fn places_are_in_bytes() {
        let text = "я 😀 wrold";
        assert_eq!(to_bytes(text, &[(5, 5)]), vec![8..13]);
        assert_eq!(&text[8..13], "wrold");
        assert!(to_bytes(text, &[(9, 9)]).is_empty());
    }
}
