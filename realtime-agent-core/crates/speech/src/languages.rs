use std::collections::{HashMap, HashSet};

use crate::catalog::{Catalog, Model};

/// How many of the system's languages a suggestion takes, before English is added.
const MOST_SUGGESTED: usize = 3;

/// A language's base code, lower case: "zh-Hans-CN" is "zh".
fn canonical_language(language: &str) -> String {
    let base = language.trim().to_lowercase();
    base.split('-').next().unwrap_or_default().to_string()
}

/// The code a language is matched by: its base code, with the codes that name one language
/// twice made one ("no" is "nb", "tl" is "fil", "iw" is "he", "jw" is "jv"). For matching
/// languages and reading measurements, not for passing to a model.
pub fn language_identity(language: &str) -> String {
    let base = canonical_language(language);
    match base.as_str() {
        "tl" => "fil".into(),
        "no" => "nb".into(),
        "iw" => "he".into(),
        "jw" => "jv".into(),
        _ => base,
    }
}

/// Whether `tag` is Chinese in traditional characters: "zh-Hant", and "zh-TW" or "zh_HK", which name
/// no script and are read in them.
pub fn is_traditional(tag: &str) -> bool {
    let tag = tag.trim().to_lowercase().replace('_', "-");
    let mut parts = tag.split('-');
    let chinese = parts.next() == Some("zh");
    let more: Vec<&str> = parts.collect();
    let is_there = |all: &[&str]| more.iter().any(|part| all.contains(part));
    chinese && (is_there(&["hant"]) || is_there(&["tw", "hk", "mo"]) && !is_there(&["hans"]))
}

/// The model's own code for `language`: the same code if it has it, regional variant and all,
/// else its code for the same language.
pub(crate) fn resolve_model_language<'a>(
    languages: &'a [String],
    language: &str,
) -> Option<&'a str> {
    let wanted = language.trim().to_lowercase();
    languages
        .iter()
        .find(|code| code.to_lowercase() == wanted)
        .or_else(|| {
            let identity = language_identity(language);
            languages
                .iter()
                .find(|code| language_identity(code) == identity)
        })
        .map(String::as_str)
}

pub(crate) fn model_matches_language(model: &Model, language: &str) -> bool {
    resolve_model_language(&model.languages, language).is_some()
}

/// The detector's code for each language it tells apart, by language identity.
pub(crate) fn detector_codes(catalog: &Catalog) -> HashMap<String, String> {
    catalog
        .model(&catalog.language_detector)
        .expect("the bundled catalog has its language detector")
        .languages
        .iter()
        .map(|code| (language_identity(code), code.clone()))
        .collect()
}

/// Whether the model needs the separate language detector to tell its languages apart.
fn requires_language_detector(model: &Model) -> bool {
    !model.capabilities.language_detection
        && model
            .languages
            .iter()
            .map(|code| language_identity(code))
            .collect::<HashSet<_>>()
            .len()
            > 1
}

/// Of the preferred languages, the model's codes for those it speaks, in the order preferred,
/// one per language.
fn compatible_preferences<'a>(model: &'a Model, preferred: &[String]) -> Vec<&'a str> {
    let mut seen = HashSet::new();
    preferred
        .iter()
        .filter_map(|language| resolve_model_language(&model.languages, language))
        .filter(|code| seen.insert(language_identity(code)))
        .collect()
}

/// The language to tell the model when the user set none: for a model that speaks several
/// languages and cannot tell which it hears, its code for the first of the `preferred` ones that
/// it speaks. None for a model that tells by itself or speaks one language, and when it speaks
/// none of them. Without it such a model takes its own default, English, whatever is spoken.
pub fn language_to_tell<'a>(model: &'a Model, preferred: &[String]) -> Option<&'a str> {
    if !requires_language_detector(model) {
        return None;
    }
    compatible_preferences(model, preferred).first().copied()
}

/// The preferred languages the model speaks but neither it nor the detector can tell apart
/// from the others.
pub(crate) fn undetectable_preferences<'a>(
    detector: &HashMap<String, String>,
    model: &'a Model,
    preferred: &[String],
) -> Vec<&'a str> {
    if !requires_language_detector(model) {
        return Vec::new();
    }
    compatible_preferences(model, preferred)
        .into_iter()
        .filter(|code| !detector.contains_key(&language_identity(code)))
        .collect()
}

/// The languages to suggest to someone whose system lists `tags` as its preferred languages,
/// most preferred first ("en-US", "zh-Hans-CN", or "zh_CN" as Linux writes it): the first three
/// that some transcription model of the catalog speaks, each once, as identities, and English
/// with them. Chinese in traditional characters is "zh-Hant", which also says what it is to be
/// written in.
pub fn suggested_languages<S: AsRef<str>>(tags: &[S]) -> Vec<String> {
    let spoken: HashSet<String> = Catalog::bundled()
        .models
        .iter()
        .filter(|model| model.role == "asr")
        .flat_map(|model| model.languages.iter().map(|code| language_identity(code)))
        .collect();
    let mut languages: Vec<String> = Vec::new();
    for tag in tags {
        if languages.len() == MOST_SUGGESTED {
            break;
        }
        let tag = tag.as_ref().replace('_', "-");
        let language = language_identity(&tag);
        let is_there = languages
            .iter()
            .any(|one| language_identity(one) == language);
        if spoken.contains(&language) && !is_there {
            languages.push(match is_traditional(&tag) {
                true => "zh-Hant".into(),
                false => language,
            });
        }
    }
    if !languages.iter().any(|language| language == "en") {
        languages.push("en".into());
    }
    languages
}
