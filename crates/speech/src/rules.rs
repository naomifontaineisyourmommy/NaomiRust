//! Which speech models there are (tdesktop's `speech_model_rules`): the
//! server's list (`messages.getTranscriptionModels`) and the files on disk
//! become recognizers by language set, the Silero VAD and the language
//! identifier; the languages' rows and which model each one routes to.

use std::collections::BTreeMap;

/// `kListRequestInterval`, `kEmptyListRefresh`, `kListRefresh` (ms).
pub const LIST_REQUEST_INTERVAL: i64 = 60 * 1000;
pub const EMPTY_LIST_REFRESH: i64 = 3600 * 1000;
pub const LIST_REFRESH: i64 = 86400 * 1000;
pub const MAX_MODEL_CODES: usize = 256;
pub const MAX_DOCUMENT_SIZE: i64 = 512 * 1024 * 1024;
const MAX_CODE_LENGTH: usize = 64;
const MAX_FILE_NAME_LENGTH: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    Recognizer,
    Vad,
    LanguageIdentifier,
}

/// A model's file on the server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Document {
    pub id: u64,
    pub access_hash: u64,
    pub file_reference: Vec<u8>,
    pub size: i64,
    pub dc_id: i32,
}

/// `ListedEntry`: one `transcriptionModel` of the server's list.
#[derive(Clone, Debug, Default)]
pub struct ListedEntry {
    pub codes: Vec<String>,
    pub document: Document,
    pub version: i32,
}

/// `InstalledEntry`: a file on disk with its sidecar.
#[derive(Clone, Debug, Default)]
pub struct InstalledEntry {
    pub codes: Vec<String>,
    pub file_codes: Vec<String>,
    pub file_name: String,
    pub document: Document,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub key: String,
    pub codes: Vec<String>,
    pub document: Document,
    pub version: i32,
    pub kind: EntryKind,
    pub superseded: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Model {
    pub key: String,
    pub codes: Vec<String>,
    pub effective_codes: Vec<String>,
    pub bases: Vec<String>,
    pub file_name: String,
    pub document: Document,
    pub installed_id: u64,
    pub version: i32,
    pub listed: bool,
}

/// A row of "Supported languages": a base language and its first model.
#[derive(Clone, Debug)]
pub struct LanguageRow {
    pub base: String,
    pub model: usize,
}

#[derive(Clone, Debug, Default)]
pub struct ModelList {
    pub entries: Vec<Entry>,
    pub models: Vec<Model>,
    pub rows: Vec<LanguageRow>,
    /// The base language -> the best model for it.
    pub routes: BTreeMap<String, usize>,
    pub vad: Option<usize>,
    pub language_identifier: Option<usize>,
}

impl ModelList {
    /// `Catalog::model`: the model a language routes to.
    pub fn model(&self, base: &str) -> Option<&Model> {
        self.routes
            .get(&base_language(base))
            .map(|&i| &self.models[i])
    }

    /// `Catalog::entry`: the listed entry of a key, unless superseded.
    pub fn entry(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| !e.superseded && e.key == key)
    }

    pub fn vad_entry(&self) -> Option<&Entry> {
        self.vad.map(|i| &self.entries[i])
    }

    pub fn identifier_entry(&self) -> Option<&Entry> {
        self.language_identifier.map(|i| &self.entries[i])
    }

    /// `Catalog::variants`.
    pub fn variants(&self, base: &str) -> Vec<String> {
        self.model(base)
            .map_or_else(Vec::new, |m| variants(m, base))
    }

    /// `Catalog::chooseVariant`.
    pub fn choose_variant(&self, base: &str, picked: &str) -> String {
        self.model(base)
            .map_or_else(|| base_language(base), |m| choose_variant(m, base, picked))
    }

    /// No recognizer in the list (`Catalog::_empty`).
    pub fn empty(&self) -> bool {
        !self.entries.iter().any(|e| e.kind == EntryKind::Recognizer)
    }
}

fn is_ascii_letter_or_digit(ch: char) -> bool {
    ch.is_ascii_alphanumeric()
}

fn is_device_name(stem: &str) -> bool {
    let upper = stem.to_ascii_uppercase();
    if upper.len() == 4 && upper.ends_with(|c: char| c.is_ascii_digit()) {
        let prefix = &upper[..3];
        return prefix == "COM" || prefix == "LPT";
    }
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
}

fn has_subtags(code: &str) -> bool {
    code.contains('-')
}

fn find_code<'a>(codes: &'a [String], code: &str) -> Option<&'a String> {
    codes.iter().find(|c| c.eq_ignore_ascii_case(code))
}

fn unique_codes(codes: &[String], valid: impl Fn(&str) -> bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(codes.len());
    for code in codes {
        if valid(code) && find_code(&out, code).is_none() {
            out.push(code.clone());
        }
    }
    out
}

fn normalize_codes(codes: &[String]) -> Vec<String> {
    unique_codes(codes, is_safe_code)
}

fn join_sorted(mut list: Vec<String>) -> String {
    list.sort();
    list.join(",")
}

fn key_of(codes: &[String]) -> String {
    join_sorted(codes.iter().map(|c| c.to_lowercase()).collect())
}

fn bases_of(codes: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for code in codes {
        let base = base_language(code);
        if !out.contains(&base) {
            out.push(base);
        }
    }
    out
}

fn base_key_of(codes: &[String]) -> String {
    join_sorted(bases_of(codes))
}

/// `LikelyScript`: the script a language is usually written in (Qt's
/// `QLocale(language).script()`), for the languages with variants by script.
fn likely_script(base: &str) -> Option<&'static str> {
    Some(match base {
        "uz" | "en" | "az" | "tr" | "id" | "ms" | "de" | "fr" | "es" | "it" | "pt" | "pl"
        | "nl" | "sv" | "fi" | "et" | "lv" | "lt" | "sl" | "hr" | "bs" | "ro" | "cs" | "sk"
        | "hu" | "vi" | "tk" | "so" | "sw" | "ha" | "yo" => "Latn",
        "ru" | "uk" | "be" | "bg" | "mk" | "sr" | "kk" | "ky" | "tg" | "mn" | "tt" => "Cyrl",
        "ar" | "fa" | "ur" | "ps" | "sd" | "ug" => "Arab",
        "hi" | "mr" | "ne" | "sa" => "Deva",
        "bn" | "as" => "Beng",
        "zh" => "Hans",
        "ja" => "Jpan",
        "ko" => "Kore",
        "km" => "Khmr",
        "th" => "Thai",
        "he" | "yi" => "Hebr",
        "el" => "Grek",
        "ka" => "Geor",
        "hy" => "Armn",
        "ta" => "Taml",
        "te" => "Telu",
        "gu" => "Gujr",
        "pa" => "Guru",
        "kn" => "Knda",
        "ml" => "Mlym",
        "si" => "Sinh",
        "my" => "Mymr",
        "am" => "Ethi",
        "lo" => "Laoo",
        _ => return None,
    })
}

fn read_entries(listed: &[ListedEntry]) -> Vec<Entry> {
    let mut out = Vec::with_capacity(listed.len());
    for entry in listed {
        let codes = normalize_codes(&entry.codes);
        let key = key_of(&codes);
        let kind = kind_of(&key);
        if codes.is_empty()
            || codes.len() > MAX_MODEL_CODES
            || entry.document.id == 0
            || entry.document.size <= 0
            || entry.document.size > MAX_DOCUMENT_SIZE
            || (kind == EntryKind::Recognizer && !is_safe_file_name(&model_file_name(&codes)))
        {
            continue;
        }
        out.push(Entry {
            key,
            codes,
            document: entry.document.clone(),
            version: entry.version,
            kind,
            superseded: false,
        });
    }
    out
}

fn pick_special(entries: &[Entry], kind: EntryKind) -> Option<usize> {
    let mut out: Option<usize> = None;
    for (i, e) in entries.iter().enumerate() {
        if e.kind == kind && out.is_none_or(|r| e.version > entries[r].version) {
            out = Some(i);
        }
    }
    out
}

struct Candidate {
    model: Model,
    entry: Option<usize>,
}

fn find_candidate<'a>(candidates: &'a mut [Candidate], key: &str) -> Option<&'a mut Candidate> {
    candidates.iter_mut().find(|c| c.model.key == key)
}

fn outdated(entries: &[Entry], base_keys: &[String], index: usize) -> bool {
    entries.iter().enumerate().any(|(i, e)| {
        e.kind == EntryKind::Recognizer
            && base_keys[i] == base_keys[index]
            && e.version > entries[index].version
    })
}

fn listed_candidates(entries: &[Entry]) -> Vec<Candidate> {
    let base_keys: Vec<String> = entries.iter().map(|e| base_key_of(&e.codes)).collect();
    let mut out: Vec<Candidate> = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        if entry.kind != EntryKind::Recognizer
            || outdated(entries, &base_keys, i)
            || out.iter().any(|c| c.model.key == entry.key)
        {
            continue;
        }
        out.push(Candidate {
            model: Model {
                key: entry.key.clone(),
                codes: entry.codes.clone(),
                effective_codes: entry.codes.clone(),
                bases: bases_of(&entry.codes),
                file_name: model_file_name(&entry.codes),
                document: entry.document.clone(),
                installed_id: 0,
                version: entry.version,
                listed: true,
            },
            entry: Some(i),
        });
    }
    out
}

fn apply_installed(model: &mut Model, installed: &InstalledEntry) {
    model.file_name = installed.file_name.clone();
    model.installed_id = installed.document.id;
    let file_codes = unique_codes(&installed.file_codes, |c| !c.is_empty());
    if !file_codes.is_empty() {
        model.bases = bases_of(&file_codes);
        model.effective_codes = file_codes;
    }
}

fn add_installed(candidates: &mut Vec<Candidate>, entries: &[Entry], installed: &[InstalledEntry]) {
    for file in installed {
        let codes = normalize_codes(&file.codes);
        let key = key_of(&codes);
        if codes.is_empty()
            || codes.len() > MAX_MODEL_CODES
            || file.document.id == 0
            || !is_safe_file_name(&file.file_name)
            || kind_of(&key) != EntryKind::Recognizer
        {
            continue;
        }
        if let Some(candidate) = find_candidate(candidates, &key) {
            if candidate.model.installed_id == 0 {
                apply_installed(&mut candidate.model, file);
            }
        } else if !entries.iter().any(|e| e.key == key) {
            let mut model = Model {
                key,
                bases: bases_of(&codes),
                effective_codes: codes.clone(),
                codes,
                document: file.document.clone(),
                ..Default::default()
            };
            apply_installed(&mut model, file);
            candidates.push(Candidate { model, entry: None });
        }
    }
}

fn best_other_quality(candidates: &[Candidate], index: usize, base: &str) -> usize {
    candidates
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != index)
        .map(|(_, c)| quality(&c.model, base))
        .max()
        .unwrap_or(0)
}

fn held_by(model: &Model, other: &Model) -> bool {
    other.bases.len() > model.bases.len()
        && model
            .bases
            .iter()
            .all(|b| quality(other, b) >= quality(model, b))
}

fn superseded(candidates: &[Candidate], index: usize) -> bool {
    let model = &candidates[index].model;
    let mut improved = false;
    for base in &model.bases {
        let q = quality(model, base);
        let best = best_other_quality(candidates, index, base);
        if best < q {
            return false;
        }
        improved |= best > q;
    }
    if improved {
        return true;
    }
    candidates
        .iter()
        .enumerate()
        .any(|(i, c)| i != index && held_by(model, &c.model))
}

fn prune(candidates: &mut Vec<Candidate>) {
    let mut i = 0;
    while i != candidates.len() {
        if superseded(candidates, i) {
            candidates.remove(i);
            i = 0;
        } else {
            i += 1;
        }
    }
}

fn fill_languages(list: &mut ModelList) {
    let models = &list.models;
    for (i, model) in models.iter().enumerate() {
        for base in &model.bases {
            if !list.rows.iter().any(|r| &r.base == base) {
                list.rows.push(LanguageRow {
                    base: base.clone(),
                    model: i,
                });
            }
        }
    }
    for row in &list.rows {
        let mut route = row.model;
        let mut best = quality(&models[route], &row.base);
        for (i, model) in models.iter().enumerate().skip(row.model + 1) {
            let q = quality(model, &row.base);
            if q > best {
                route = i;
                best = q;
            }
        }
        list.routes.insert(row.base.clone(), route);
    }
}

/// `IsSafeCode`: letters and digits in `-`-separated non-empty subtags.
pub fn is_safe_code(code: &str) -> bool {
    if code.is_empty() || code.chars().count() > MAX_CODE_LENGTH {
        return false;
    }
    let mut subtag = 0;
    for ch in code.chars() {
        if ch == '-' {
            if subtag == 0 {
                return false;
            }
            subtag = 0;
        } else if is_ascii_letter_or_digit(ch) {
            subtag += 1;
        } else {
            return false;
        }
    }
    subtag > 0
}

pub fn kind_of(key: &str) -> EntryKind {
    match key {
        "tinylid" => EntryKind::LanguageIdentifier,
        "silero-vad" => EntryKind::Vad,
        _ => EntryKind::Recognizer,
    }
}

/// `BaseLanguage`: the code before the first `-`, lowercase.
pub fn base_language(code: &str) -> String {
    code.split('-').next().unwrap_or("").to_lowercase()
}

/// `SetKey`: a language set's key (its codes, lowercase, sorted).
pub fn set_key(codes: &[String]) -> String {
    key_of(&normalize_codes(codes))
}

/// `ModelFileName`: the codes joined by `-` (by `+` when one has subtags).
pub fn model_file_name(codes: &[String]) -> String {
    if codes.is_empty() {
        return String::new();
    }
    let separator = if codes.iter().any(|c| has_subtags(c)) {
        "+"
    } else {
        "-"
    };
    codes.join(separator) + ".tzf"
}

pub fn is_safe_file_name(name: &str) -> bool {
    if name.is_empty()
        || name.chars().count() > MAX_FILE_NAME_LENGTH
        || name.starts_with('.')
        || name.ends_with('.')
    {
        return false;
    }
    if !name
        .chars()
        .all(|ch| is_ascii_letter_or_digit(ch) || "._+-".contains(ch))
    {
        return false;
    }
    !is_device_name(name.split('.').next().unwrap_or(""))
}

/// `BuildModelList`.
pub fn build_model_list(listed: &[ListedEntry], installed: &[InstalledEntry]) -> ModelList {
    let mut result = ModelList {
        entries: read_entries(listed),
        ..Default::default()
    };
    let mut candidates = listed_candidates(&result.entries);
    add_installed(&mut candidates, &result.entries, installed);
    prune(&mut candidates);

    result.vad = pick_special(&result.entries, EntryKind::Vad);
    result.language_identifier = pick_special(&result.entries, EntryKind::LanguageIdentifier);
    for i in 0..result.entries.len() {
        result.entries[i].superseded = Some(i) != result.vad
            && Some(i) != result.language_identifier
            && !candidates.iter().any(|c| c.entry == Some(i));
    }
    result.models = candidates.into_iter().map(|c| c.model).collect();
    fill_languages(&mut result);
    result
}

/// `Variants`: the model's codes of a base language.
pub fn variants(model: &Model, base: &str) -> Vec<String> {
    let lowered = base.to_lowercase();
    model
        .effective_codes
        .iter()
        .filter(|c| base_language(c) == lowered)
        .cloned()
        .collect()
}

/// `Quality`: how well a model knows a language (its variants, more with
/// subtags).
pub fn quality(model: &Model, base: &str) -> usize {
    let v = variants(model, base);
    v.len() * 2 + usize::from(v.iter().any(|c| has_subtags(c)))
}

/// `ChooseVariant`: the picked one, else the usual script's, else the first.
pub fn choose_variant(model: &Model, base: &str, picked: &str) -> String {
    let lowered = base.to_lowercase();
    let v = variants(model, &lowered);
    if v.is_empty() {
        return lowered;
    }
    if let Some(chosen) = find_code(&v, picked) {
        return chosen.clone();
    }
    if let Some(script) = likely_script(&lowered)
        && let Some(usual) = find_code(&v, &format!("{lowered}-{script}"))
    {
        return usual.clone();
    }
    v[0].clone()
}

/// `ListStamps`.
#[derive(Clone, Copy, Debug, Default)]
pub struct ListStamps {
    pub fetched_at: i64,
    pub app_version: i32,
    pub library_version: i32,
    pub empty: bool,
}

/// `ListRefreshAt`: when the list is asked for again (ms since the epoch).
pub fn list_refresh_at(
    stamps: ListStamps,
    app_version: i32,
    library_version: i32,
    now: i64,
) -> i64 {
    let interval = if stamps.empty {
        EMPTY_LIST_REFRESH
    } else {
        LIST_REFRESH
    };
    if stamps.fetched_at <= 0
        || stamps.fetched_at > i64::MAX - interval
        || stamps.app_version != app_version
        || stamps.library_version != library_version
    {
        return now;
    }
    stamps.fetched_at + interval
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(codes: &[&str], id: u64, version: i32) -> ListedEntry {
        ListedEntry {
            codes: codes.iter().map(|c| c.to_string()).collect(),
            document: Document {
                id,
                size: 1000,
                ..Default::default()
            },
            version,
        }
    }

    #[test]
    fn list_routes_languages() {
        let list = build_model_list(
            &[
                listed(&["en", "ru", "uk"], 1, 1),
                listed(&["fr", "de"], 2, 1),
                listed(&["silero-vad"], 3, 1),
                listed(&["tinylid"], 4, 1),
                listed(&["uz-Latn", "uz-Cyrl"], 5, 1),
            ],
            &[],
        );
        assert_eq!(list.models.len(), 3);
        assert_eq!(list.vad, Some(2));
        assert_eq!(list.language_identifier, Some(3));
        let bases: Vec<&str> = list.rows.iter().map(|r| r.base.as_str()).collect();
        assert_eq!(bases, ["en", "ru", "uk", "fr", "de", "uz"]);
        assert_eq!(list.model("ru").unwrap().key, "en,ru,uk");
        assert_eq!(list.variants("uz").len(), 2);
        assert_eq!(list.choose_variant("uz", ""), "uz-Latn");
        assert_eq!(list.choose_variant("uz", "uz-cyrl"), "uz-Cyrl");
        assert_eq!(
            model_file_name(&list.model("uz").unwrap().codes),
            "uz-Latn+uz-Cyrl.tzf"
        );
    }

    #[test]
    fn newer_versions_supersede() {
        let list = build_model_list(
            &[listed(&["en", "ru"], 1, 1), listed(&["ru", "en"], 2, 2)],
            &[],
        );
        assert_eq!(list.models.len(), 1);
        assert_eq!(list.models[0].document.id, 2);
        assert!(list.entries[0].superseded);
    }

    #[test]
    fn bigger_sets_hold_smaller() {
        let list = build_model_list(&[listed(&["en"], 1, 1), listed(&["en", "fa"], 2, 1)], &[]);
        assert_eq!(list.models.len(), 1);
        assert_eq!(list.models[0].key, "en,fa");
    }

    #[test]
    fn codes_and_names() {
        assert!(is_safe_code("uz-Latin-Russian"));
        assert!(!is_safe_code("-en"));
        assert!(!is_safe_code("en_US"));
        assert!(!is_safe_file_name("CON.tzf"));
        assert!(is_safe_file_name("en-ru-uk.tzf"));
        assert_eq!(set_key(&["RU".into(), "en".into()]), "en,ru");
        assert_eq!(
            list_refresh_at(ListStamps::default(), 1, 6, 100),
            100,
            "never fetched: now"
        );
    }
}
