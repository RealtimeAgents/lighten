//! A way to look that a team brings, beside the app's own (`zoom`, `find`, `recent`): any model of the
//! session asks for it in a line that begins with its word, and has what it shows with its next look at
//! the screen, or in the answer to its call when it is Live. Who carries such a line out does not know
//! which it is (`session/screen/looks.rs`): one written once is there for the agents of the
//! configuration, for Live and for a team that thinks up its steps.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use ra_commands::{Where, goes, split_description};
use ra_protocol::Point;

use crate::cx::{BoxFuture, Cx, Refused};

/// It does nothing on the screen and needs no right to act.
pub trait Look: Send + Sync {
    /// What a line of it begins with: small letters, digits, `-` and `_`, and no command of the app's.
    fn word(&self) -> &str;

    /// What the models are told of it, in the form of the commands' own lines: how it is written, and what
    /// it shows.
    fn told(&self) -> &str;

    /// How many older screens it needs ([`Cx::screens`]).
    fn keeps(&self) -> usize {
        0
    }

    /// Then the model is told that it did not answer.
    fn within(&self) -> Duration {
        Duration::from_secs(10)
    }

    /// Looks, while everything else goes on. What it refuses, it says why to the model that asked.
    fn look(self: Arc<Self>, cx: Cx, asked: Asked) -> BoxFuture<Result<Shown, Refused>>;
}

/// One line of a model's.
#[derive(Debug, Clone, PartialEq)]
pub struct Asked {
    pub line: String,
    /// What follows the word.
    pub with: String,
    /// The screen's size in pixels, and how large the model takes it to be where it writes places.
    pub image: [f64; 2],
    pub written_in: [f64; 2],
    /// When it asked, since the task began, as the older screens are counted ([`crate::round::Past`]).
    pub at: Duration,
}

impl Asked {
    /// A place as the model wrote it, in the screen's pixels.
    pub fn at(&self, [x, y]: Point) -> Point {
        let [width, height] = self.image;
        let [across, down] = self.written_in;
        [x * width / across, y * height / down]
    }
}

/// What the model is told and shown.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shown {
    pub text: String,
    /// JPEGs.
    pub pictures: Vec<Bytes>,
}

/// The word that `line` begins with, after what it says in brackets, and what follows that.
pub(crate) fn begins(line: &str) -> (&str, &str) {
    let line = split_description(line).1.trim();
    let word = line.split_once(char::is_whitespace);
    word.map_or((line, ""), |(word, with)| (word, with.trim()))
}

/// What is wrong with the words of these.
pub(crate) fn wrong(looks: &[Arc<dyn Look>]) -> Option<String> {
    let sign = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_".contains(c);
    looks.iter().enumerate().find_map(|(k, look)| {
        let word = look.word();
        if word.is_empty() || !word.chars().all(sign) {
            return Some(format!(
                "a look begins with a word of small letters, and `{word}` is none"
            ));
        }
        if goes(word, Where::Reply).is_some() {
            return Some(format!(
                "`{word}` is a command of the app's: a look has a word of its own"
            ));
        }
        let twice = looks[..k].iter().any(|one| one.word() == word);
        twice.then(|| format!("two looks begin with `{word}`"))
    })
}
