//! What the app takes on this computer (docs/code/bridge.md, "Storage"), and the speech models among it, which
//! the user may delete: what lies in the app's own folder of models, but for the one that is in use.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ra_embed::speech::choice;
use ra_protocol::app_files::AppFile;
use ra_speech::{Catalog, is_whole};
use ra_words::say;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::bridge::{Answer, Refused};
use crate::config::Folder;

/// What only the app for one system knows of how it hears.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hears {
    /// The system's languages, the user's own first: a model is picked for them where the configuration
    /// names neither.
    pub languages: Vec<String>,
    /// The model WhisperKit runs where the configuration names none; none where there is no WhisperKit.
    pub whisper: Option<String>,
}

/// How the folder of a model of WhisperKit's is called, before the model's own name.
const WHISPER: &str = "openai_whisper-";

/// The end of a file's name while it is downloaded ([`ra_speech::download`]).
const PART: &str = ".part";

/// The folder of the speech models in the app's.
pub fn models_dir(folder: &Folder) -> PathBuf {
    folder.at(AppFile::SpeechModels)
}

/// A speech model on the disk, or what is there of one.
struct Model {
    /// The catalog's, or the name of its file or folder for one that is none of the catalog's.
    id: String,
    name: String,
    places: Vec<PathBuf>,
    bytes: u64,
    /// Its download came to a part of it.
    half: bool,
}

/// All sizes, in bytes: it goes through every file, which may take a moment.
pub fn get(folder: &Folder, config: &Value, hears: &Hears) -> Value {
    let used = in_use(folder, config, hears);
    let mut models = models(&models_dir(folder));
    models.sort_by_key(|model| (used.as_ref() != Some(&model.id), u64::MAX - model.bytes));
    let models = models.into_iter().map(|model| {
        json!({
            "id": model.id, "name": model.name, "bytes": model.bytes, "half": model.half,
            "in_use": used.as_ref() == Some(&model.id),
        })
    });
    json!({
        "bytes": taken(&folder.0),
        "models": models.collect::<Vec<_>>(),
        "records": folder.records(config).map_or(0, |records| taken(&records)),
    })
}

/// Deletes a speech model, as the user clicked on.
pub fn delete_model(folder: &Folder, config: &Value, hears: &Hears, id: &str) -> Answer {
    let mut models = models(&models_dir(folder)).into_iter();
    let model = models.find(|model| model.id == id);
    let model = model.ok_or_else(|| Refused::invalid(say!("page.no_speech_model", id = id)))?;
    if in_use(folder, config, hears).as_deref() == Some(id) {
        return Err(Refused::invalid(say!(
            "page.speech_model_in_use",
            name = model.name
        )));
    }
    for place in model.places {
        let gone = match place.is_dir() {
            true => std::fs::remove_dir_all(place),
            false => std::fs::remove_file(place),
        };
        gone.map_err(|why| Refused::failed(why.to_string()))?;
    }
    Ok(json!({}))
}

/// The model that writes down what the user says, by its id; none where that is no model of this folder.
fn in_use(folder: &Folder, config: &Value, hears: &Hears) -> Option<String> {
    let voice = &config["voice"];
    match voice["engine"].as_str().unwrap_or("local") {
        "local" => {
            let languages = json!(hears.languages).to_string();
            let chosen = choice(&voice.to_string(), &languages, &models_dir(folder));
            chosen["model"]["id"].as_str().map(String::from)
        }
        "whisper" => {
            let named = voice["whisper"]["model"].as_str();
            let model = named.or(hears.whisper.as_deref())?;
            Some(format!("{WHISPER}{model}"))
        }
        _ => None,
    }
}

/// What is in `folder` of speech models, each with what an earlier download left of it.
fn models(folder: &Path) -> Vec<Model> {
    // The folder may be a link of the user's to another disk. What is a link in it leads to something that is
    // not the app's.
    let Ok(folder) = folder.canonicalize() else {
        return Vec::new();
    };
    let mut models: BTreeMap<String, Model> = BTreeMap::new();
    for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
        let place = entry.path();
        let file = entry.file_name().to_string_lossy().into_owned();
        let its_own = place.canonicalize().is_ok_and(|real| real == place);
        if file.starts_with('.') || !its_own {
            continue;
        }
        let whole = file.strip_suffix(PART).unwrap_or(&file);
        let mut all = Catalog::bundled().offered().into_iter();
        let known = all.find(|model| model.file().filename == whole);
        let id = known.map_or(whole, |model| &model.id).to_string();
        let model = models.entry(id.clone()).or_insert_with(|| Model {
            id,
            name: known.map_or_else(|| title(whole), |model| model.name.clone()),
            places: Vec::new(),
            bytes: 0,
            half: false,
        });
        model.half |= match known {
            Some(known) => !is_whole(&place, known.file()),
            None => whole != file,
        };
        model.bytes += taken(&place);
        model.places.push(place);
    }
    models.into_values().collect()
}

/// What a file or folder that no catalog has is called: `openai_whisper-large-v3-v20240930_626MB` is "Whisper
/// large v3", for its day and its size say nothing to the user.
fn title(file: &str) -> String {
    let Some(model) = file.strip_prefix(WHISPER) else {
        return file.into();
    };
    let number = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    let is_day = |part: &str| {
        part.strip_prefix('v')
            .is_some_and(|day| day.len() == 8 && number(day))
    };
    let is_size = |part: &str| part.strip_suffix("MB").is_some_and(number);
    let parts = model.split(['-', '_']);
    let parts = parts.filter(|part| !is_day(part) && !is_size(part));
    let parts: Vec<&str> = ["Whisper"].into_iter().chain(parts).collect();
    parts.join(" ")
}

/// How many bytes the file has, or all the files in a folder together; not those that a link leads to.
fn taken(place: &Path) -> u64 {
    let Ok(meta) = place.symlink_metadata() else {
        return 0;
    };
    if !meta.is_dir() {
        return meta.len();
    }
    let all = std::fs::read_dir(place).into_iter().flatten().flatten();
    all.map(|entry| taken(&entry.path())).sum()
}
