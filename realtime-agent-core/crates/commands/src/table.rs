//! What is a command: every word a line may begin with, what reads it and where it may be written.
//!
//! Whoever reads lines asks [`what_is`] and nothing else, so that no word is prose to one reader
//! and a command to another. A new command is a row of [`COMMANDS`], what its family's parser makes
//! of it, and its line in the text that tells models of the family. A new family is one more answer
//! in each reader, which does not build without it.
//!
//! Those texts are not put together from rows: [`crate::GRAMMAR`] has lines about two words, words
//! with several lines, and an order for whoever reads it.

use crate::goals::first_word;
use crate::split_description;

use Family::{Common, Consult, Jobs, List, Memory, Page, Watch};
use Where::{Call, Client, Paused, Policy, Prepared, Reply};

/// The commands that one parser reads and one part of a session carries out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    /// Those of [`crate::GRAMMAR`], which every session has: [`crate::parse`].
    Common,
    /// The list of a persistent task: [`crate::goals::parse`].
    List,
    /// The jobs of command-line agents: [`crate::jobs::parse`].
    Jobs,
    /// What the user wants kept: [`crate::memory::parse`].
    Memory,
    /// The text of the page in front: [`crate::page::parse`].
    Page,
    /// The wait of a persistent task, which the session reads itself.
    Watch,
    /// A question to a model that only looks, which the session reads itself.
    Consult,
}

/// Where a line is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Where {
    /// In a reply of an agent, or a round of a team's.
    Reply,
    /// After a `watch ... for`, to be carried out once that shows.
    Prepared,
    /// In the answer to what the user says to a paused task.
    Paused,
    /// In a call of Live's tool.
    Call,
    /// By a program outside, over MCP.
    Client,
    /// By a policy, which writes the word with its values and no line.
    Policy,
}

/// A row of [`COMMANDS`].
#[derive(Debug)]
pub struct Entry {
    pub word: &'static str,
    pub family: Family,
    /// Whether words in brackets may stand before it ([`split_description`]).
    pub described: bool,
    /// Where it may be written. Of `wait` that is its plain form: what waits for something is an
    /// agent's own.
    pub goes: &'static [Where],
}

/// Every command. The common ones are named in this order to a model whose line begins with none.
pub const COMMANDS: &[Entry] = &[
    entry("click", Common, &[Reply, Prepared, Call, Client, Policy]),
    entry("double", Common, &[Reply, Prepared, Call, Client, Policy]),
    entry("triple", Common, &[Reply, Prepared, Call, Client]),
    entry("right", Common, &[Reply, Prepared, Call, Client, Policy]),
    entry("middle", Common, &[Reply, Prepared, Call, Client]),
    entry("move", Common, &[Reply, Prepared, Call, Client, Policy]),
    entry("hover", Common, &[Reply, Prepared, Call, Client]),
    entry("drag", Common, &[Reply, Prepared, Call, Client, Policy]),
    entry("scroll", Common, &[Reply, Prepared, Call, Client, Policy]),
    entry(
        "mousedown",
        Common,
        &[Reply, Prepared, Call, Client, Policy],
    ),
    entry("mouseup", Common, &[Reply, Prepared, Call, Client, Policy]),
    entry("type", Common, &[Reply, Prepared, Call, Client, Policy]),
    entry("press", Common, &[Reply, Prepared, Call, Client, Policy]),
    entry("keydown", Common, &[Reply, Prepared, Call, Client, Policy]),
    entry("keyup", Common, &[Reply, Prepared, Call, Client, Policy]),
    entry("hold", Common, &[Reply, Prepared, Call, Client, Policy]),
    entry("wait", Common, &[Reply, Prepared, Call, Client]),
    entry("release", Common, &[Reply, Prepared, Call, Client, Policy]),
    entry("zoom", Common, &[Reply, Call]),
    entry("find", Common, &[Reply, Call]),
    entry("open", Common, &[Reply, Prepared, Call, Client]),
    entry("confirm", Common, &[Reply, Prepared, Call, Client]),
    entry("say", Common, &[Reply, Prepared, Paused, Client]),
    entry("ask", Common, &[Reply]),
    entry("remember", Common, &[Reply]),
    entry("recent", Common, &[Reply, Call]),
    entry("note", Common, &[Reply]),
    entry("handover", Common, &[Reply]),
    entry("policy", Common, &[Reply]),
    entry("done", Common, &[Reply]),
    entry("fail", Common, &[Reply]),
    entry("item", List, &[Reply, Call]),
    entry("job", Jobs, &[Reply]),
    entry("memory", Memory, &[Reply, Paused]),
    entry("memory?", Memory, &[Reply, Paused]),
    entry("forget", Memory, &[Reply, Paused]),
    undescribed("read", Page, &[Reply]),
    undescribed("watch", Watch, &[Reply]),
    undescribed("consult", Consult, &[Reply]),
];

const fn entry(word: &'static str, family: Family, goes: &'static [Where]) -> Entry {
    Entry {
        word,
        family,
        described: true,
        goes,
    }
}

const fn undescribed(word: &'static str, family: Family, goes: &'static [Where]) -> Entry {
    Entry {
        described: false,
        ..entry(word, family, goes)
    }
}

/// What a line is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// Blank, or the fence of a block of code: no line at all.
    Nothing,
    Prose,
    /// The parser of this family says what it does, or what is wrong with it.
    Command(Family),
    /// A command that does not go there, and why, in words the model can act on. What is wrong
    /// with the line itself its reader may say first.
    NotHere(Family, String),
}

/// What `line` is where it is written, in a session that `has` what the commands of these families
/// are for: the words of the others are prose, and no model is told of them.
pub fn what_is(line: &str, at: Where, has: impl Fn(Family) -> bool) -> Line {
    let line = line.trim();
    if line.is_empty() || line.starts_with("```") {
        return Line::Nothing;
    }
    let (_, command) = split_description(line);
    let (written, rest) = first_word(command);
    let Some(entry) = entry_of(written).filter(|entry| has(entry.family)) else {
        return Line::Prose;
    };
    if is_sentence(entry.family, written != entry.word, rest) {
        return Line::Prose;
    }
    let bracketed = command.len() < line.len();
    let why = if bracketed && !entry.described {
        let word = entry.word;
        format!("no words in brackets go before `{word}`: write the line without them")
    } else if entry.goes.contains(&at) {
        return Line::Command(entry.family);
    } else if at == Prepared {
        ONLY_PREPARED.into()
    } else {
        no_command(written)
    };
    Line::NotHere(entry.family, why)
}

/// Whether a line that begins with a word of `family` is a sentence, as models write some.
/// `capital`: the word is not in small letters, as a sentence begins; `rest` is what follows it.
fn is_sentence(family: Family, capital: bool, rest: &str) -> bool {
    match family {
        // "read the page first": the command has a number at most.
        Page => rest.contains(char::is_whitespace),
        // "Watch the bar": the command has its seconds first.
        Watch => capital && !rest.starts_with(|c: char| c.is_ascii_digit()),
        // "Consult the manual": the command begins with a word too.
        Consult => capital,
        Common | List | Jobs | Memory => false,
    }
}

/// Why a line cannot be prepared.
const ONLY_PREPARED: &str = "after `watch ... for` come the commands to carry out once it shows: \
                             only actions, `wait`, `confirm` and `say`. Write anything else \
                             before the watch";

/// What a line that begins with `word` is told where that is no command.
pub(crate) fn no_command(word: &str) -> String {
    let common = COMMANDS.iter().filter(|entry| entry.family == Common);
    let words: Vec<&str> = common.map(|entry| entry.word).collect();
    let words = words.join(" ");
    format!("`{word}` is not a command; a line starts with one of: {words}")
}

fn entry_of(word: &str) -> Option<&'static Entry> {
    let mut all = COMMANDS.iter();
    all.find(|entry| entry.word.eq_ignore_ascii_case(word))
}

/// The command's word that `line` begins with.
pub fn word_of(line: &str) -> Option<&'static str> {
    let (written, _) = first_word(split_description(line).1);
    entry_of(written).map(|entry| entry.word)
}

/// Whether the command of this very `word` goes there; `None` when there is none.
pub fn goes(word: &str, at: Where) -> Option<bool> {
    let entry = entry_of(word).filter(|entry| entry.word == word)?;
    Some(entry.goes.contains(&at))
}
