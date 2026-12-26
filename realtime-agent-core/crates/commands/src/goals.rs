//! The lines with which a model makes and changes the list of a persistent task: `item`, then
//! what becomes of the item. [`parse`] reads one; the core keeps the list.
//!
//! What came, what is done and what is taken up again carry what on the screen shows it, so
//! that no item moves on the model's word alone.

use crate::{ParseError, split_description};

/// The lines, as the instructions of a persistent task state them.
pub const GRAMMAR: &str = "\
The task's list, with items numbered from 1:
  item do WHAT                    add something to do
  item wait WHAT -> WHAT TO DO    add something to wait for, and what to do when it comes
  item came N SEEN                what item N waits for is here; SEEN is what on the screen shows it
  item again N SEEN               it came and you did it, and it may come again; or a done item is to be done once more
  item done N SEEN                item N is done and nothing more of it is to come; SEEN shows it
  item drop N WHY                 item N is not needed, or cannot be done in any way";

/// What some of [`crate::GRAMMAR`]'s commands do in a persistent task, in the place of their lines
/// there.
const OTHERWISE: [&str; 3] = [
    "  ask TEXT             ask the user, and go on: the answer comes as their words; with nothing else to do, `watch` for it",
    "  done TEXT            nothing on the task's list is left; TEXT, and the lines after it, are your answer to the user",
    "  fail TEXT            you see no way to go on, and TEXT says why: you are asked for another",
];

/// `line` of [`crate::GRAMMAR`], as a persistent task is told it.
pub fn otherwise(line: &'static str) -> &'static str {
    let verb = |line: &'static str| line.split_whitespace().next();
    let own = OTHERWISE.iter().find(|own| verb(own) == verb(line));
    own.copied().unwrap_or(line)
}

/// One change of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    /// Something to do.
    Do(String),
    /// Something to wait for, and what to do when it comes.
    Wait {
        what: String,
        then: String,
    },
    Came {
        item: usize,
        seen: String,
    },
    Again {
        item: usize,
        seen: String,
    },
    Done {
        item: usize,
        seen: String,
    },
    Drop {
        item: usize,
        why: String,
    },
}

/// Reads a line that is about the list ([`crate::Family::List`]).
pub fn parse(line: &str) -> Result<Edit, ParseError> {
    let (_, rest) = first_word(split_description(line).1);
    let (change, rest) = first_word(rest);
    let edit = match change.to_ascii_lowercase().as_str() {
        "do" if rest.is_empty() => return Err(ParseError("write: item do WHAT".into())),
        "do" => Edit::Do(rest.to_string()),
        "wait" => match rest.split_once("->").map(|(a, b)| (a.trim(), b.trim())) {
            Some((what, then)) if !what.is_empty() && !then.is_empty() => Edit::Wait {
                what: what.to_string(),
                then: then.to_string(),
            },
            _ => return Err(ParseError("write: item wait WHAT -> WHAT TO DO".into())),
        },
        "came" => {
            let (item, seen) = numbered(rest, "came", "what on the screen shows it")?;
            Edit::Came { item, seen }
        }
        "again" => {
            let (item, seen) = numbered(rest, "again", "what on the screen shows it")?;
            Edit::Again { item, seen }
        }
        "done" => {
            let (item, seen) = numbered(rest, "done", "what on the screen shows it")?;
            Edit::Done { item, seen }
        }
        "drop" => {
            let (item, why) = numbered(rest, "drop", "why")?;
            Edit::Drop { item, why }
        }
        _ => {
            return Err(ParseError(
                "after `item` comes one of: do, wait, came, again, done, drop".into(),
            ));
        }
    };
    Ok(edit)
}

/// The item's number and the words after it, which say `what`.
fn numbered(rest: &str, change: &str, what: &str) -> Result<(usize, String), ParseError> {
    let (number, words) = first_word(rest);
    let Ok(item) = number.parse() else {
        return Err(ParseError(format!(
            "write the item's number after `item {change}`"
        )));
    };
    if words.is_empty() {
        return Err(ParseError(format!(
            "after `item {change} {item}` write {what}"
        )));
    }
    Ok((item, words.to_string()))
}

/// The first word and what follows it, without the spaces around either.
pub(crate) fn first_word(text: &str) -> (&str, &str) {
    let text = text.trim();
    text.split_once(char::is_whitespace)
        .map_or((text, ""), |(word, rest)| (word, rest.trim_start()))
}
