//! A host may lack a command: nothing can be opened by its name there, or nobody is there to
//! answer an `ask` or a `confirm`. It says so when it starts ([`Config::lacks`]). The model is then
//! not told of the command, and one it writes all the same is refused in a line. Where nothing is
//! lacking every text is what it is without this.

use crate::Config;

/// What a question to the user comes to where nobody answers: what the model is told, and what a
/// member's code gets ([`crate::member::Cx::ask_user`]). It is no word of the user's.
pub(crate) const NOBODY: &str = "nobody is here to answer: decide yourself, from the task and \
                                 what is on the screen, and go on";

/// What the texts say of a command in the middle of a paragraph, and what they say without it. The
/// rules are a line each, and go whole ([`Config::told`]).
const SAID: [(&str, &str, &str); 4] = [
    // Of the commands prepared for what is waited for (`session/task/awaited.rs`).
    (
        "confirm",
        "`wait`, `confirm` and `say` can be prepared; `confirm` goes before what it would go\n\
         before in any reply.",
        "`wait` and `say` can be prepared.",
    ),
    // Of what became of a line (`locate.rs`, `prompt.rs`).
    ("open", "`open ", "switch to `"),
    // Of what Live can do.
    ("open", ", opening an app", ""),
    (
        "confirm",
        "it takes actions and `confirm`",
        "it takes actions",
    ),
];

impl Config {
    /// Whether the model can have `command` carried out here.
    pub(crate) fn has(&self, command: &str) -> bool {
        !self.lacks.iter().any(|one| one == command)
    }

    /// Why `line` is not carried out, in words for the model, when it is a command that is lacking.
    pub(crate) fn lacking(&self, line: &str) -> Option<String> {
        let command = ra_commands::word_of(line)?;
        if self.has(command) {
            return None;
        }
        Some(match command {
            "ask" | "confirm" => NOBODY.into(),
            _ => format!("there is no `{command}` here: use what is on the screen"),
        })
    }

    /// `text`, which tells the model of its commands or of what became of one, without what it says
    /// of those that are lacking. Each request has all of the instructions go through here: where
    /// nothing is lacking they are not copied.
    pub(crate) fn told(&self, text: impl Into<String>) -> String {
        let text = text.into();
        if self.lacks.is_empty() {
            return text;
        }
        let rule = |line: &str| {
            let names = |command: &String| {
                line.contains(&format!("`{command} ")) || line.contains(&format!("`{command}`"))
            };
            line.trim_start().starts_with("- ") && self.lacks.iter().any(names)
        };
        let kept = text.split_inclusive('\n').filter(|line| !rule(line));
        let said = SAID.iter().filter(|(command, ..)| !self.has(command));
        said.fold(kept.collect(), |text: String, (_, with, without)| {
            text.replace(with, without)
        })
    }
}
