//! Which model a configuration's `voice` section means.

use ra_words::{Wording, say};
use serde::Deserialize;

use crate::catalog::{Catalog, Model};
use crate::languages::suggested_languages;
use crate::picks::Role;

/// The fields of the app's `voice` section that say which model the `local` engine runs. The
/// section has others (the shell reads them); they are not looked at here.
#[derive(Debug, Default, Deserialize)]
struct Voice {
    // Read by `spoken_languages`; named here so that a list of the wrong kind is refused.
    #[serde(rename = "languages")]
    _languages: Option<Vec<String>>,
    local: Option<Local>,
}

#[derive(Debug, Default, Deserialize)]
struct Local {
    model: Option<String>,
}

/// What a `voice` section means for the `local` engine.
#[derive(Debug)]
pub struct Choice<'a> {
    /// The languages the user speaks: `voice.languages`, or the ones suggested from the
    /// system's preferred languages when it sets none.
    pub languages: Vec<String>,
    /// The model to run.
    pub model: &'a Model,
}

/// The offered model the `local` engine runs for the `voice` section of a configuration, and
/// the user's languages. `system_languages` are the system's preferred languages, most preferred
/// first ("en-US"). `local.model` names an offered model by its id; without it the Recommended
/// pick for the languages is the model.
///
/// Fails with words for the user naming the field when the section does not read, names a model
/// that is not offered, or the languages have no pick.
pub fn choose<'a>(
    catalog: &'a Catalog,
    voice: &serde_json::Value,
    system_languages: &[String],
) -> Result<Choice<'a>, Wording> {
    let languages = spoken_languages(voice, system_languages);
    let voice = Voice::deserialize(voice)
        .map_err(|error| say!("speech.no_section", why = error.to_string()))?;
    let model = match voice.local.and_then(|local| local.model) {
        Some(id) => catalog.offered_model(&id).ok_or_else(|| {
            let ids: Vec<&str> = catalog.offered().iter().map(|m| m.id.as_str()).collect();
            say!("speech.not_offered", id = id.as_str(), ids = ids.join(", "))
        })?,
        None => catalog
            .picks(&languages)
            .into_iter()
            .find(|pick| pick.role == Role::Recommended)
            .map(|pick| pick.model)
            .ok_or_else(|| say!("speech.nobody_speaks", languages = languages.join(", ")))?,
    };
    Ok(Choice { languages, model })
}

/// The languages the user speaks by a `voice` section: `voice.languages`, or, when it lists none,
/// those suggested from `system_languages`, the system's preferred languages (see
/// [`suggested_languages`]). Entries that are not text are left out.
pub fn spoken_languages(voice: &serde_json::Value, system_languages: &[String]) -> Vec<String> {
    let listed: Vec<String> = voice["languages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|language| language.as_str().map(str::to_string))
        .collect();
    if listed.is_empty() {
        suggested_languages(system_languages)
    } else {
        listed
    }
}
