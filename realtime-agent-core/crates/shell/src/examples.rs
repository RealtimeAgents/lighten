//! The teams that come with the app as examples (realtime-agent-core/examples/python/teams,
//! copied beside the app when it is packed). Settings lists them and adds one at a click: a copy
//! among the user's files, which runs only after their yes, as any Python file there.

use std::path::PathBuf;

use ra_words::Wording;
use serde_json::{Value, json};

use crate::bridge::Refused;

pub struct Examples(pub PathBuf);

impl Examples {
    /// Each file with what it is called and does, by the file's own words. Nothing of it is run.
    pub fn list(&self) -> Value {
        let files = std::fs::read_dir(&self.0).into_iter().flatten().flatten();
        let mut names: Vec<String> = files
            .filter_map(|file| file.file_name().into_string().ok())
            .collect();
        names.sort();
        let all = names.iter().filter_map(|name| {
            let text = self.text(name).ok()?;
            let title = said(&text, "title").unwrap_or_else(|| name.clone());
            Some(json!({"file": name, "title": title, "info": said(&text, "info").unwrap_or_default()}))
        });
        all.collect()
    }

    /// The text of the example `file`, one of the list.
    pub fn text(&self, file: &str) -> Result<String, Refused> {
        let is_one = file.ends_with(".py") && !file.contains(['/', '\\', ':']);
        let text = is_one.then(|| std::fs::read_to_string(self.0.join(file)));
        // In a git checkout on Windows the lines may end as Windows' do.
        let text = text.and_then(Result::ok);
        let none = || Refused::invalid(format!("There is no example called {file}."));
        text.map(|text| text.replace("\r\n", "\n")).ok_or_else(none)
    }
}

/// What its first class says of itself in the line `NAME = "…"`, or in several languages:
/// `NAME = {"en": "…", "zh-Hans": "…"}`.
fn said(text: &str, name: &str) -> Option<String> {
    let start = format!("    {name} = ");
    let words = text.lines().find_map(|line| line.strip_prefix(&start))?;
    serde_json::from_str::<Wording>(words)
        .ok()
        .map(|words| words.shown())
}
