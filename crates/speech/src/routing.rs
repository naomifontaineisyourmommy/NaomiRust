//! Which model and languages hear a recording (tdesktop's `speech_routing`):
//! the language identifier's verdict picks the model, the keyboard's and the
//! chosen languages lead when there is none.

use crate::rules::{Model, ModelList, base_language, quality};

const FRAME_SAMPLES: usize = 480;
const MARGIN_FRAMES: usize = 7;
const NOISE_MARGIN: f64 = 12.;
const MIN_THRESHOLD: f64 = -55.;
const FINAL_MIN_SPEECH: usize = 500;
const FINAL_SURE_AT: f32 = 0.6;
const NEVER_SURE: f32 = 2.;
const SWITCH_CONFIRMED: f32 = 0.8;
const STEPS: [usize; 4] = [1000, 2000, 5000, 10000];
const PAUSE_GROWTH: usize = 100;
const MIN_PROBABILITY: f32 = 0.1;

/// A model and the languages it is told to hear (the first leads).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub key: String,
    pub bases: Vec<String>,
}

/// `RouteContext`.
pub struct RouteContext<'a> {
    pub candidates: Vec<String>,
    pub enabled: Vec<String>,
    pub downloaded: &'a dyn Fn(&str) -> bool,
    pub auto_download: bool,
}

/// `Verdict`: the identifier's top language.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Verdict {
    pub language: String,
    pub probability: f32,
    pub sure: bool,
}

fn has(model: &Model, base: &str) -> bool {
    model.bases.iter().any(|b| b == base)
}

fn first_language(list: &ModelList, candidates: &[String], enabled: &[String]) -> String {
    if !enabled.is_empty() {
        return candidates
            .iter()
            .find(|b| enabled.contains(b))
            .unwrap_or(&enabled[0])
            .clone();
    }
    candidates
        .iter()
        .find(|b| list.routes.contains_key(*b))
        .cloned()
        .unwrap_or_default()
}

fn others_in(model: &Model, first: &str, others: &[String]) -> usize {
    others
        .iter()
        .filter(|o| o.as_str() != first && has(model, o))
        .count()
}

fn best_model<'a>(
    list: &'a ModelList,
    first: &str,
    others: &[String],
    downloaded: &dyn Fn(&str) -> bool,
) -> Option<&'a Model> {
    let mut result = None;
    let mut best = 0;
    for model in &list.models {
        let q = quality(model, first);
        if q == 0 {
            continue;
        }
        let score =
            1000 * q + 10 * others_in(model, first, others) + usize::from(downloaded(&model.key));
        if score > best {
            result = Some(model);
            best = score;
        }
    }
    result
}

fn allowed(context: &RouteContext, model: &Model, base: &str) -> bool {
    if base == "en"
        || context.candidates.iter().any(|c| c == base)
        || context.enabled.iter().any(|c| c == base)
    {
        return true;
    }
    !context
        .candidates
        .iter()
        .any(|other| other != "en" && has(model, other))
}

fn model_for<'a>(
    list: &'a ModelList,
    context: &RouteContext,
    current: &Route,
    base: &str,
    sure: bool,
) -> Option<&'a Model> {
    let fetch = context.auto_download && (sure || context.candidates.iter().any(|c| c == base));
    let fits = |model: &Model| has(model, base) && allowed(context, model, base);
    if let Some(m) = list.models.iter().find(|m| m.key == current.key)
        && fits(m)
        && (fetch || (context.downloaded)(&m.key))
    {
        return Some(m);
    }
    if let Some(m) = list
        .models
        .iter()
        .find(|m| fits(m) && (context.downloaded)(&m.key))
    {
        return Some(m);
    }
    list.routes
        .get(base)
        .map(|&i| &list.models[i])
        .filter(|m| fetch && fits(m))
}

fn sure_at(speech_ms: usize) -> f32 {
    match speech_ms {
        0..1000 => NEVER_SURE,
        1000..2000 => 0.85,
        2000..5000 => 0.75,
        5000..10000 => 0.6,
        _ => 0.5,
    }
}

fn take_verdict(labels: &[String], probabilities: &[f32], sure_at: f32) -> Verdict {
    let Some((i, &top)) = probabilities
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1).then(b.0.cmp(&a.0)))
    else {
        return Verdict::default();
    };
    let language = labels.get(i).cloned().unwrap_or_default();
    let speech = language != "other" && language != "nospeech";
    Verdict {
        sure: speech && top >= sure_at,
        language,
        probability: top,
    }
}

/// `KeyboardCandidates`: the base languages of keyboard layout tags.
pub fn keyboard_candidates(tags: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for tag in tags {
        let base = base_language(&tag.replace('_', "-"));
        if !base.is_empty() && base != "und" && !out.contains(&base) {
            out.push(base);
        }
    }
    out
}

/// `StartingRoute`.
pub fn starting_route(list: &ModelList, context: &RouteContext) -> Option<Route> {
    let first_model = list.models.first()?;
    let candidates = &context.candidates;
    let enabled = &context.enabled;
    let others = if enabled.is_empty() {
        candidates
    } else {
        enabled
    };
    let first = first_language(list, candidates, enabled);
    let model = if first.is_empty() {
        None
    } else {
        best_model(list, &first, others, context.downloaded)
    };
    let Some(model) = model else {
        let fallback = list
            .models
            .iter()
            .find(|m| (context.downloaded)(&m.key))
            .unwrap_or(first_model);
        return Some(Route {
            key: fallback.key.clone(),
            bases: fallback.bases.clone(),
        });
    };
    let mut result = Route {
        key: model.key.clone(),
        bases: vec![first.clone()],
    };
    for other in others {
        if *other != first && has(model, other) {
            result.bases.push(other.clone());
        }
    }
    Some(result)
}

/// `RouteFor`: the model for a language the identifier is sure of.
pub fn route_for(
    list: &ModelList,
    context: &RouteContext,
    current: &Route,
    base: &str,
) -> Option<Route> {
    model_for(list, context, current, base, true).map(|m| Route {
        key: m.key.clone(),
        bases: vec![base.to_string()],
    })
}

/// `RouteAmong`: the model most of the likely languages go to.
pub fn route_among(
    list: &ModelList,
    context: &RouteContext,
    current: &Route,
    labels: &[String],
    probabilities: &[f32],
) -> Option<Route> {
    let mut assigned: Vec<Option<usize>> = vec![None; labels.len()];
    let mut mass = vec![0f32; list.models.len()];
    for i in 0..labels.len() {
        if probabilities[i] < MIN_PROBABILITY {
            continue;
        }
        if let Some(m) = model_for(list, context, current, &labels[i], false) {
            let index = list.models.iter().position(|x| std::ptr::eq(x, m))?;
            assigned[i] = Some(index);
            mass[index] += probabilities[i];
        }
    }
    let (best, &top) = mass
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1).then(b.0.cmp(&a.0)))?;
    if top <= 0. {
        return None;
    }
    let model = &list.models[best];
    let mut order: Vec<usize> = (0..labels.len()).collect();
    order.sort_by(|&a, &b| probabilities[b].total_cmp(&probabilities[a]));
    let mut result = Route {
        key: model.key.clone(),
        bases: Vec::new(),
    };
    for i in order {
        if assigned[i] == Some(best) {
            result.bases.push(labels[i].clone());
        }
    }
    if let Some(first) = current.bases.first()
        && has(model, first)
        && !result.bases.contains(first)
    {
        result.bases.push(first.clone());
    }
    Some(result)
}

/// `RestrictLanguages`: the keyboard's languages, then every label a model
/// could hear (what the identifier may answer while recording).
pub fn restrict_languages(
    list: &ModelList,
    context: &RouteContext,
    current: &Route,
    labels: &[String],
) -> Vec<String> {
    let mut result = context.candidates.clone();
    for label in labels {
        if !result.contains(label) && model_for(list, context, current, label, true).is_some() {
            result.push(label.clone());
        }
    }
    result
}

/// `RecordedRoute`: the route for a whole recording (a voice message) from
/// the identifier's probabilities; `None` when a language is likely but no
/// model knows it.
pub fn recorded_route(
    list: &ModelList,
    downloaded: &dyn Fn(&str) -> bool,
    labels: &[String],
    probabilities: &[f32],
) -> Option<Route> {
    let context = RouteContext {
        candidates: Vec::new(),
        enabled: Vec::new(),
        downloaded,
        // The caller decides if a model may download.
        auto_download: true,
    };
    let start = starting_route(list, &context);
    let verdict = take_verdict(labels, probabilities, FINAL_SURE_AT);
    let start = start?;
    if verdict.language.is_empty() || verdict.language == "nospeech" {
        Some(start)
    } else if verdict.sure {
        route_for(list, &context, &start, &verdict.language)
    } else if verdict.probability >= FINAL_SURE_AT {
        None
    } else {
        route_among(list, &context, &start, labels, probabilities)
    }
}

fn frame_energy(frame: &[i16]) -> f64 {
    let sum: f64 = frame
        .iter()
        .map(|&s| {
            let v = f64::from(s) / 32768.;
            v * v
        })
        .sum();
    10. * (sum / FRAME_SAMPLES as f64 + 1e-12).log10()
}

/// `SpeechOnly`: the louder frames (and a margin around them), as floats,
/// for the language identifier.
pub fn speech_only(samples: &[i16]) -> Vec<f32> {
    let frames = samples.len() / FRAME_SAMPLES;
    if frames == 0 {
        return Vec::new();
    }
    let energies: Vec<f64> = (0..frames)
        .map(|f| frame_energy(&samples[f * FRAME_SAMPLES..(f + 1) * FRAME_SAMPLES]))
        .collect();
    let mut sorted = energies.clone();
    let k = frames / 10;
    sorted.select_nth_unstable_by(k, |a, b| a.total_cmp(b));
    let threshold = (sorted[k] + NOISE_MARGIN).max(MIN_THRESHOLD);
    let mut keep = vec![false; frames];
    for (f, &energy) in energies.iter().enumerate() {
        if energy > threshold {
            let from = f.saturating_sub(MARGIN_FRAMES);
            let till = (f + MARGIN_FRAMES + 1).min(frames);
            keep[from..till].fill(true);
        }
    }
    let mut out = Vec::with_capacity(keep.iter().filter(|k| **k).count() * FRAME_SAMPLES);
    for f in 0..frames {
        if keep[f] {
            out.extend(
                samples[f * FRAME_SAMPLES..(f + 1) * FRAME_SAMPLES]
                    .iter()
                    .map(|&s| f32::from(s) / 32768.),
            );
        }
    }
    out
}

/// `LiveCheckDue`: the next step of speech was reached, or the speech
/// stopped growing (a pause) with something new since the last answer.
pub fn live_check_due(speech_ms: usize, previous_ms: usize, answered_ms: usize) -> bool {
    if let Some(&next) = STEPS.iter().find(|&&step| step > answered_ms)
        && speech_ms >= next
    {
        return true;
    }
    speech_ms >= STEPS[0]
        && speech_ms.saturating_sub(previous_ms) < PAUSE_GROWTH
        && speech_ms.saturating_sub(answered_ms) >= PAUSE_GROWTH
}

/// `LiveVerdict`.
pub fn live_verdict(labels: &[String], probabilities: &[f32], speech_ms: usize) -> Verdict {
    take_verdict(labels, probabilities, sure_at(speech_ms))
}

/// `SwitchAllowed`: once a language was confirmed, only a surer one moves
/// recognition to another model.
pub fn switch_allowed(verdict: &Verdict, confirmed: bool) -> bool {
    !confirmed || verdict.probability >= SWITCH_CONFIRMED
}

/// `FinalCheckDue`: enough speech to ask the identifier.
pub fn final_check_due(speech_ms: usize) -> bool {
    speech_ms >= FINAL_MIN_SPEECH
}

/// `FinalVerdict`.
pub fn final_verdict(labels: &[String], probabilities: &[f32], speech_ms: usize) -> Verdict {
    take_verdict(labels, probabilities, FINAL_SURE_AT.min(sure_at(speech_ms)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{Document, ListedEntry, build_model_list};

    fn list() -> ModelList {
        let listed = |codes: &[&str], id| ListedEntry {
            codes: codes.iter().map(|c| c.to_string()).collect(),
            document: Document {
                id,
                size: 10,
                ..Default::default()
            },
            version: 1,
        };
        build_model_list(
            &[listed(&["en", "ru", "uk"], 1), listed(&["fr", "de"], 2)],
            &[],
        )
    }

    #[test]
    fn sure_verdict_routes_to_its_model() {
        let list = list();
        let labels: Vec<String> = ["en", "fr", "other"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let route = recorded_route(&list, &|_| false, &labels, &[0.1, 0.8, 0.1]).unwrap();
        assert_eq!(route.key, "de,fr");
        assert_eq!(route.bases, ["fr"]);
    }

    #[test]
    fn unsure_verdict_sums_by_model() {
        let list = list();
        let labels: Vec<String> = ["ru", "uk", "fr"].iter().map(|s| s.to_string()).collect();
        // Unsure: only downloaded models are taken.
        assert!(recorded_route(&list, &|_| false, &labels, &[0.35, 0.3, 0.35]).is_none());
        let route = recorded_route(&list, &|_| true, &labels, &[0.35, 0.3, 0.35]).unwrap();
        assert_eq!(route.key, "en,ru,uk");
        assert_eq!(route.bases[..2], ["ru", "uk"]);
    }

    #[test]
    fn silence_keeps_the_start() {
        let list = list();
        let route = recorded_route(&list, &|k| k == "de,fr", &[], &[]).unwrap();
        assert_eq!(route.key, "de,fr");
        assert!(speech_only(&[0i16; 100]).is_empty());
    }
}
