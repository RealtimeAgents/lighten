//! Instant commands: a few short phrases the core turns into one action at once, without asking
//! a model, which would take seconds.
//!
//! Only a whole utterance that is exactly one of the phrases matches, once [`normalize`]d:
//! "scroll down please", "scroll down 3" and "复制这段" go to the model as before. The action
//! runs through the gate like a model's (the right to act, the checks, allowed apps), and a
//! running task goes on; its acting agent is told what ran with its next request.
//!
//! The app's own are `instant.json` beside this file, by language; the configuration's
//! `session.instant`, in the same shape, adds to them.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use ra_commands::{Command, Points, Space, parse};
use ra_protocol::Platform;
use serde::{Deserialize, Serialize};

/// One instant command.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "Written")]
pub struct InstantCommand {
    /// What the user is shown when it is matched.
    pub show: String,
    pub does: Does,
    /// The line in place of `does` where the shortcuts are a PC's.
    pub pc: Option<String>,
    /// The utterances that mean it, as [`normalize`] leaves them.
    pub phrases: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Does {
    /// A line of the command language, run like a model's. `X Y` in it is the pointer when the
    /// newest frame shows it, or else the frame's centre: a scroll lands where the user is
    /// looking, and the pointer stays where they left it.
    Line(String),
    /// What the stop key does: what is under way is taken back, the task under way ends as
    /// stopped, and the right to act is given up.
    Stop,
    /// Lets a task go on that stands at one of its limits ([`goes_on`]). Said at any other time
    /// it goes to the model, as all other words do.
    GoOn,
}

/// A command as the file and the configuration have it: a `line`, `"stop": true` or
/// `"go_on": true`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    show: String,
    #[serde(default)]
    line: Option<String>,
    #[serde(default)]
    pc: Option<String>,
    #[serde(default)]
    stop: bool,
    #[serde(default)]
    go_on: bool,
    /// By language, for whoever reads the file: a text is looked up in all of them.
    phrases: BTreeMap<String, Vec<String>>,
}

impl TryFrom<Written> for InstantCommand {
    type Error = String;

    fn try_from(written: Written) -> Result<Self, String> {
        let show = written.show;
        let action = |line: String| {
            let space = Space {
                points: Points::Pixels,
                image: [1, 1],
                from: [0.0; 2],
            };
            match parse(&line.replace("X Y", "0 0"), &space) {
                Ok(Some(Command::Act(_))) => Ok(line),
                Ok(_) => Err(format!("instant `{show}`: `{line}` is no action")),
                Err(error) => Err(format!("instant `{show}`: `{line}`: {}", error.0)),
            }
        };
        let does = match (written.line, written.stop, written.go_on) {
            (Some(line), false, false) => Does::Line(action(line)?),
            (None, true, false) => Does::Stop,
            (None, false, true) => Does::GoOn,
            _ => {
                return Err(format!(
                    "instant `{show}` needs one of a `line`, `\"stop\": true` and `\"go_on\": true`"
                ));
            }
        };
        let pc = written.pc.map(action).transpose()?;
        let said = written.phrases.values().flatten();
        let phrases: Vec<String> = said.map(|phrase| normalize(phrase)).collect();
        if phrases.iter().any(String::is_empty) {
            return Err(format!("instant `{show}`: a phrase without words"));
        }
        Ok(Self {
            show,
            does,
            pc,
            phrases,
        })
    }
}

impl InstantCommand {
    /// What it does on the shell's system.
    pub fn on(&self, platform: Platform) -> Does {
        match &self.pc {
            Some(line) if matches!(platform, Platform::Windows | Platform::Linux) => {
                Does::Line(line.clone())
            }
            _ => self.does.clone(),
        }
    }
}

/// The app's own.
pub fn standard() -> &'static [InstantCommand] {
    static STANDARD: LazyLock<Vec<InstantCommand>> = LazyLock::new(|| {
        serde_json::from_str(include_str!("instant.json")).expect("a test reads the file")
    });
    &STANDARD
}

/// The instant command the whole text is, if it is one: of `own`, the configuration's
/// (`session.instant`), before the app's.
pub fn find<'a>(text: &str, own: &'a [InstantCommand]) -> Option<&'a InstantCommand> {
    means(text, own).find(|command| command.does != Does::GoOn)
}

fn means<'a>(
    text: &str,
    own: &'a [InstantCommand],
) -> impl Iterator<Item = &'a InstantCommand> + use<'a> {
    let text = normalize(text);
    own.iter()
        .chain(standard())
        .filter(move |command| command.phrases.contains(&text))
}

/// Whether the whole text is a word that lets a task go on, which no model has to read.
pub fn goes_on(text: &str, own: &[InstantCommand]) -> bool {
    means(text, own).any(|command| command.does == Does::GoOn)
}

/// Whether the whole text is a word that stops.
pub fn stops(text: &str, own: &[InstantCommand]) -> bool {
    find(text, own).is_some_and(|command| command.does == Does::Stop)
}

/// The text as phrases are written: lower case, without the punctuation at either end, and
/// with one space between two Latin words and none next to a Chinese character, as speech
/// recognition writes "按 Enter" and a keyboard "按Enter".
pub fn normalize(text: &str) -> String {
    let punctuation = |c: char| c.is_whitespace() || ".,!?;:。，！？；：、…~～".contains(c);
    let mut out = String::new();
    for word in text.trim_matches(punctuation).split_whitespace() {
        let joined = out.chars().next_back().is_some_and(|c| c.is_ascii())
            && word.chars().next().is_some_and(|c| c.is_ascii());
        if joined {
            out.push(' ');
        }
        out.push_str(&word.to_lowercase());
    }
    out
}
