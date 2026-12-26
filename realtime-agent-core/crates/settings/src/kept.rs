//! The policies and the tools that models wrote and the app keeps (`kept.*`,
//! docs/code/bridge.md): for the page where the user looks after them. What each does is in
//! [`ra_core::shelf`].

use std::path::{Path, PathBuf};

use ra_core::share;
use ra_core::shelf::{self, Kind};
use ra_protocol::app_files::AppFile;
use serde::Deserialize;
use serde_json::{Value, json};

/// One of them, and what is to be done with it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct One {
    kind: Kind,
    name: String,
    #[serde(default)]
    on: Option<bool>,
    #[serde(default)]
    version: Option<usize>,
    /// A policy's version by the number it keeps, in the place of `version`.
    #[serde(default)]
    number: Option<u32>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    keep: Option<bool>,
}

/// The tools' folder: the one the configuration names, or that beside it; and for how many days a
/// policy waits there for the user's word.
fn folder(config: &Path) -> Result<(PathBuf, u64), String> {
    let wrong = |error: String| format!("{}: {error}", config.display());
    let text = std::fs::read_to_string(config).map_err(|error| wrong(error.to_string()))?;
    let whole: Value = serde_json::from_str(&text).map_err(|error| wrong(error.to_string()))?;
    let policy = &whole["session"]["policy"];
    let named = policy["folder"].as_str();
    let folder = named.map_or_else(|| AppFile::Tools.beside(config), PathBuf::from);
    let days = policy["waits_days"].as_u64();
    Ok((folder, days.unwrap_or(shelf::WAITS_DAYS)))
}

pub(super) fn answer(config: &Path, method: &str, params: &Value) -> Result<Value, String> {
    let (folder, days) = folder(config)?;
    if method == "list" {
        return Ok(json!({
            "waiting": shelf::waiting(&folder, days),
            "policies": shelf::all(Kind::Policy, &folder),
            "tools": shelf::all(Kind::Tool, &folder),
            "shipped": shelf::shipped(),
        }));
    }
    if method == "import" {
        // The name of the file says nothing that is not in it.
        let text = params["text"].as_str().unwrap_or_default();
        return Ok(json!({ "name": share::import(&folder, text)? }));
    }
    let One {
        kind,
        name,
        on,
        version,
        number,
        title,
        keep,
    } = serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
    let version = match number {
        Some(number) if kind == Kind::Policy => Some(shelf::version(&folder, &name, number)?),
        _ => version,
    };
    match (method, on, version) {
        ("file", _, version) => {
            let path = shelf::path(kind, &folder, &name, version.unwrap_or_default())?;
            return Ok(json!({ "path": path }));
        }
        ("export", ..) if kind == Kind::Policy => {
            let (name, text) = share::export(&folder, &name)?;
            return Ok(json!({ "name": name, "text": text }));
        }
        ("set", Some(on), _) => shelf::switch(kind, &folder, &name, on)?,
        ("back", _, Some(version)) => shelf::back(kind, &folder, &name, version)?,
        ("rename", ..) if title.is_some() => {
            shelf::rename(&folder, &name, &title.unwrap_or_default())?;
        }
        ("decide", ..) if keep.is_some() => shelf::decide(&folder, &name, keep == Some(true))?,
        ("remove", ..) => shelf::remove(kind, &folder, &name)?,
        _ => return Err(format!("there is no kept.{method} with these values")),
    }
    Ok(json!({}))
}
