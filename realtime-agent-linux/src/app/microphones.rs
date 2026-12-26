//! The microphones that the desktop's sound server has, and which of them is the usual one. `pactl`
//! speaks to both servers there are, PulseAudio and PipeWire; without it nothing is listed, and the
//! microphone is changed in the desktop's settings.

use std::process::{Command, Stdio};

use ra_desktop::system::Microphone;
use serde_json::Value;

/// The programs that show a desktop's sound settings, each with what it is started with: the first that
/// is here.
const SETTINGS: &str = include_str!("../../resources/sound-settings.json");

fn pactl(arguments: &[&str]) -> Result<String, String> {
    let said = Command::new("pactl").args(arguments).output();
    let said = said.map_err(|error| format!("pactl did not start: {error}"))?;
    match said.status.success() {
        true => Ok(String::from_utf8_lossy(&said.stdout).trim().into()),
        false => Err(String::from_utf8_lossy(&said.stderr).trim().into()),
    }
}

pub fn all() -> Vec<Microphone> {
    let sources = pactl(&["--format=json", "list", "sources"]).unwrap_or_default();
    listed(
        &sources,
        &pactl(&["get-default-source"]).unwrap_or_default(),
    )
}

/// Those of `sources`, as `pactl` lists them, that hear: what the speakers play is a source too.
pub fn listed(sources: &str, usual: &str) -> Vec<Microphone> {
    let all: Vec<Value> = serde_json::from_str(sources).unwrap_or_default();
    let text = |one: &Value, name: &str| one[name].as_str().unwrap_or_default().to_string();
    all.iter()
        .filter(|one| one["properties"]["device.class"] != "monitor")
        .map(|one| Microphone {
            in_use: one["name"] == usual,
            id: text(one, "name"),
            name: text(one, "description"),
        })
        .collect()
}

pub fn choose(id: &str) -> Result<(), String> {
    pactl(&["set-default-source", id]).map(|_| ())
}

pub fn settings() -> Result<(), String> {
    let all: Vec<Vec<String>> =
        serde_json::from_str(SETTINGS).expect("the file is part of the program");
    let started = all.iter().any(|line| {
        let mut program = Command::new(&line[0]);
        let program = program.args(&line[1..]).stdin(Stdio::null());
        let child = program.stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        child
            .map(|mut child| std::thread::spawn(move || child.wait()))
            .is_ok()
    });
    match started {
        true => Ok(()),
        false => Err("no program for the sound settings was found".into()),
    }
}
