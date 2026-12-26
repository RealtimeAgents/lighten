//! The lines with which the model that acts keeps something for the user beyond the task, proposes
//! to, and lets go of what was kept. [`parse`] reads one; the core has the memory and decides.

use crate::goals::first_word;
use crate::{Family, Line, ParseError, Where, split_description, what_is};

/// The lines, as the instructions state them where the user has a memory.
pub const GRAMMAR: &str =
    "  memory TEXT          keep TEXT for the user's later tasks: what they asked you to remember
  memory always TEXT   the same for how they want things done in every task from now on";
/// Where the user may be asked too.
pub const PROPOSE: &str = "
  memory? TEXT         once this task is done, ask the user whether to keep TEXT";
/// Where there is something in it.
pub const FORGET: &str = "
  forget N             what has the number N in the user's memory goes: they want it gone, or it is no longer so";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    Keep(Text),
    Propose(Text),
    Forget(u64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Text {
    pub text: String,
    /// It holds in every task.
    pub always: bool,
}

/// Reads a line that is about the memory ([`Family::Memory`]).
pub fn parse(line: &str) -> Result<Edit, ParseError> {
    let (verb, rest) = first_word(split_description(line).1);
    let of = match verb.to_ascii_lowercase().as_str() {
        "forget" => {
            let number = rest.parse().map(Edit::Forget);
            return number.map_err(|_| ParseError("write: forget N, its number".into()));
        }
        "memory?" => Edit::Propose,
        _ => Edit::Keep,
    };
    let (first, after) = first_word(rest);
    let always = first.eq_ignore_ascii_case("always") && !after.is_empty();
    let text = if always { after } else { rest };
    match text.is_empty() {
        true => Err(ParseError(format!("write: {verb} TEXT"))),
        false => Ok(of(Text {
            text: text.into(),
            always,
        })),
    }
}

/// What a model wrote without what it had kept: for the files that tell what was done.
pub fn without(reply: &str) -> std::borrow::Cow<'_, str> {
    let is = |line: &str| {
        what_is(line, Where::Reply, |_| true) == Line::Command(Family::Memory)
            && matches!(parse(line), Ok(Edit::Keep(_) | Edit::Propose(_)))
    };
    if !reply.lines().any(is) {
        return reply.into();
    }
    let lines = reply.split_inclusive('\n').map(|line| match is(line) {
        false => line.to_string(),
        true => {
            let end = if line.ends_with('\n') { "\n" } else { "" };
            format!("{} [in the user's memory]{end}", first_word(line).0)
        }
    });
    lines.collect::<String>().into()
}
