//! The user's memory (`memory.*`, docs/code/bridge.md): for the page where they see, change and
//! delete what is remembered of them. The file and what may stand in it are [`ra_core::memory`]'s.

use std::path::{Path, PathBuf};

use ra_core::memory::{self, Change, New, Secrets};
use ra_core::{MemoryConfig, SystemClock, WallClock};
use ra_protocol::app_files::AppFile;
use ra_words::Wording;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Add {
    text: String,
    #[serde(default)]
    always: bool,
}

#[derive(Deserialize)]
struct Set {
    id: u64,
    #[serde(flatten)]
    to: Change,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Remove {
    ids: Vec<u64>,
}

/// Where the user's memory is, and what the configuration says of it: a session's own section with
/// what an app fills in, or the app's where the file says nothing.
pub(super) fn beside(mut memory: MemoryConfig, config: &Path) -> MemoryConfig {
    memory.on.get_or_insert(true);
    memory
        .file
        .get_or_insert_with(|| AppFile::Memory.beside(config));
    memory
}

fn section(config: &Path) -> Result<(PathBuf, MemoryConfig), String> {
    let wrong = |error: String| format!("{}: {error}", config.display());
    let text = std::fs::read_to_string(config).map_err(|error| wrong(error.to_string()))?;
    let mut whole: Value = serde_json::from_str(&text).map_err(|error| wrong(error.to_string()))?;
    let section = match whole["session"]["memory"].take() {
        Value::Null => MemoryConfig::default(),
        section => serde_json::from_value(section).map_err(|error| wrong(error.to_string()))?,
    };
    let section = beside(section, config);
    Ok((section.file.clone().expect("it was filled in"), section))
}

pub(super) fn answer(config: &Path, method: &str, params: &Value) -> Result<Value, String> {
    let (file, section) = section(config)?;
    let file = &*file;
    let secrets = Secrets {
        typed: None,
        words: &section.never,
    };
    let now = SystemClock.local();
    let day = now.split_whitespace().next().unwrap_or_default();
    let shown = |why: Wording| why.shown();
    match method {
        "list" => {
            // One that does not read is said on the page, which has the rest of it to show.
            let (mut memories, problem) = match memory::all(file) {
                Ok(memories) => (memories, None),
                Err(why) => (Vec::new(), Some(why.shown())),
            };
            memories.reverse();
            Ok(json!({"problem": problem, "memories": memories}))
        }
        "add" => {
            let Add { text, always } = read(params)?;
            let new = New {
                text,
                always,
                task: None,
            };
            let added = memory::add(file, new, day, secrets).map_err(shown)?;
            Ok(json!({"id": added.id}))
        }
        "set" => {
            let Set { id, to } = read(params)?;
            memory::set(file, id, to, day, secrets).map_err(shown)?;
            Ok(json!({}))
        }
        "remove" => {
            let Remove { ids } = read(params)?;
            memory::remove(file, &ids).map_err(shown)?;
            Ok(json!({}))
        }
        _ => Err(format!("there is no memory.{method}")),
    }
}

fn read<T: DeserializeOwned>(params: &Value) -> Result<T, String> {
    serde_json::from_value(params.clone()).map_err(|error| error.to_string())
}
