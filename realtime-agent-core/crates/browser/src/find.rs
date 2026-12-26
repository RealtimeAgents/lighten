//! Which browser of the user's a job's browser is: `browsers.json`, by system and in the order they
//! are looked for, or the program the configuration names.

use std::collections::HashMap;
use std::path::PathBuf;

use ra_words::{Wording, say};
use serde::Deserialize;

const FILE: &str = include_str!("../browsers.json");

#[derive(Debug, Deserialize)]
struct Known {
    name: String,
    /// A path, from the user's own folder with `~` and with a PC's `%VARIABLES%`, or a command.
    paths: Vec<String>,
}

impl Known {
    fn found(&self) -> Option<Found> {
        let program = self.paths.iter().find_map(|path| there(path))?;
        Some(Found {
            name: self.name.clone(),
            program,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub program: PathBuf,
}

/// The first of them that is there; or, in words for the user, that there is none.
pub fn find(named: Option<&str>) -> Result<Found, Wording> {
    if let Some(named) = named {
        let program = there(named);
        let program = program.ok_or_else(|| say!("browser.not_there", program = named))?;
        let name = program.file_stem().unwrap_or_default().to_string_lossy();
        return Ok(Found {
            name: name.into(),
            program,
        });
    }
    let known = known();
    known.iter().find_map(Known::found).ok_or_else(|| {
        let names: Vec<&str> = known.iter().map(|one| one.name.as_str()).collect();
        say!("browser.none", names = names.join(", "))
    })
}

/// The name of the first that is looked for, where it is there: the one most people have, for a first
/// task to be tried with.
pub fn usual() -> Option<String> {
    Some(known().first()?.found()?.name)
}

fn known() -> Vec<Known> {
    let mut systems: HashMap<String, Vec<Known>> =
        serde_json::from_str(FILE).expect("the shipped file reads");
    systems.remove(std::env::consts::OS).unwrap_or_default()
}

fn there(path: &str) -> Option<PathBuf> {
    let mut full = String::new();
    // Every other piece between percent signs is a variable's name.
    for (nth, piece) in path.split('%').enumerate() {
        match nth % 2 {
            0 => full.push_str(piece),
            _ => full.push_str(&std::env::var(piece).ok()?),
        }
    }
    let path = match full.strip_prefix("~/") {
        Some(rest) => dirs::home_dir()?.join(rest),
        None => full.into(),
    };
    match path.components().count() {
        1 => which::which(path).ok(),
        _ => path.is_file().then_some(path),
    }
}
