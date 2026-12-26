//! Policies of earlier times, whole: when one is over it is kept, and a model that is to write one for
//! the same work may begin from it. A file each, in [`FOLDER`] beside the tools: `///` lines that say
//! what it was for and how it did, an empty line, and the policy.
//!
//! Where the user is asked first ([`keep`]), it waits beside them as `NAME.new.js` until they have
//! said ([`shelf::decide`]): till then no model is told of it, nor of the tools it made.
//!
//! The name of its file is what it is known by and never changes. For the user each has a title, which
//! its writer gave it and they may change, and an id of a few characters.
//!
//! As with the tools, the engine neither reads nor writes any of it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::shows::{mean, tenth};
use crate::{Engine, learned, shelf, tools};

/// The folder in that of the tools.
pub const FOLDER: &str = "policies";
/// Another name it may have.
const BEFORE: &str = "programs";
/// The most that are listed: the newest.
const MOST_LISTED: usize = 10;
/// The longest that what one was for is told, in characters, and the longest title.
const MOST_WORDS: usize = 200;
const MOST_TITLE: usize = 40;
/// The characters of an id.
const ID: usize = 4;
/// A mean says how one does from this many rounds on: one round is luck.
const ROUNDS_TOLD_BY: usize = 2;

/// A policy that ran, as its file has it.
#[derive(Debug, Clone, PartialEq)]
pub struct Kept {
    /// The name of its file, without `.js`.
    pub name: String,
    pub id: String,
    /// What the user calls it.
    pub title: String,
    /// What it was asked for.
    pub wanted: String,
    /// How it stood at last, in its own words.
    pub did: Option<String>,
    /// The best it did, by its own measure.
    pub score: Option<f64>,
    /// How many rounds it ended, such as games that were lost, and what it did in them on average.
    pub rounds: usize,
    pub mean: Option<f64>,
    /// How long it ran, in seconds.
    pub ran_s: u64,
    /// The model that wrote it, and the day.
    pub by: String,
    /// The day it was last begun from, or else the one it was kept on.
    pub used: Option<String>,
    /// What its last change was for, as its writer said it.
    pub changed: Option<String>,
    /// Which save of it this is, the first being 1; none where its file does not say
    /// ([`shelf::numbers`]).
    pub number: Option<u32>,
    pub source: String,
}

impl Kept {
    /// The policy in the file of this name. An older one has no title and no id: these come from
    /// its words and from its name.
    pub(crate) fn read(name: &str, file: &str) -> Option<Self> {
        let (head, source) = file.split_once("\n\n")?;
        let says = |what: &str| {
            let mut lines = head.lines();
            let line = lines.find_map(|line| line.strip_prefix("/// ")?.strip_prefix(what))?;
            Some(line.trim().to_string()).filter(|line| !line.is_empty())
        };
        let words = |line: String| line.chars().take(MOST_WORDS).collect::<String>();
        let wanted = words(says("for: ")?);
        let by = words(says("by: ")?);
        let is_day = |day: &str| day.len() == 10 && day.starts_with(|c: char| c.is_ascii_digit());
        let day = by.rsplit(", ").next().filter(|day| is_day(day));
        Some(Self {
            id: says("id: ").unwrap_or_else(|| ids(name).swap_remove(0)),
            title: says("title: ").map_or_else(|| title_of(&wanted), |line| title(&line)),
            did: says("did: ").map(words),
            score: says("score: ").and_then(|score| score.parse().ok()),
            rounds: (says("rounds: ").and_then(|rounds| rounds.parse().ok())).unwrap_or(0),
            mean: says("mean: ").and_then(|mean| mean.parse().ok()),
            ran_s: says("ran: ").and_then(|ran| ran.trim_end_matches(" s").parse().ok())?,
            used: says("used: ").or(day.map(String::from)),
            changed: says("changed: ").map(words),
            number: says("number: ").and_then(|number| number.parse().ok()),
            source: source.into(),
            name: name.into(),
            wanted,
            by,
        })
    }

    fn file(&self) -> String {
        let some = |what: &str, value: Option<String>| {
            value.map_or(String::new(), |value| format!("/// {what}: {value}\n"))
        };
        [
            some("id", Some(self.id.clone())),
            some("title", Some(self.title.clone())),
            some("for", Some(self.wanted.clone())),
            some("did", self.did.clone()),
            some("score", self.score.map(|score| score.to_string())),
            some("rounds", (self.rounds > 0).then(|| self.rounds.to_string())),
            some("mean", self.mean.map(|mean| mean.to_string())),
            some("ran", Some(format!("{} s", self.ran_s))),
            some("by", Some(self.by.clone())),
            some("used", self.used.clone()),
            some("changed", self.changed.clone()),
            some("number", self.number.map(|number| number.to_string())),
            format!("\n{}", self.source),
        ]
        .concat()
    }

    /// What it does on average, over enough rounds to say so.
    pub fn average(&self) -> Option<f64> {
        self.mean.filter(|_| self.rounds >= ROUNDS_TOLD_BY)
    }

    /// Whether it does better than `other`: on average, where that one has an average, and else by the
    /// best score.
    pub fn is_better_than(&self, other: &Self) -> bool {
        let (mine, theirs) = match other.average() {
            Some(theirs) => (self.average(), Some(theirs)),
            None => (self.score, other.score),
        };
        mine.is_some_and(|mine| theirs.is_none_or(|theirs| mine > theirs))
    }
}

/// A policy that is over, and what became of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Made {
    /// It is kept, or, where the user is asked, waits for their word.
    pub policy: Option<Kept>,
    /// The one whose place it takes.
    pub before: Option<Kept>,
    /// The names of the tools it made that are kept.
    pub tools: Vec<String>,
}

/// What is known of a policy that is over besides what its engine holds.
#[derive(Debug, Clone, Copy)]
pub struct Of<'a> {
    /// What it was asked for; `None` when it did nothing at all.
    pub wanted: Option<&'a str>,
    /// Who wrote it, the day, and what the user asked for.
    pub by: &'a str,
    pub day: &'a str,
    pub task: &'a str,
    /// The name of the kept one that it began from.
    pub from: Option<&'a str>,
}

/// Where they are, in the tools' folder `tools`. One under the other name is moved there, once.
pub(crate) fn folder(tools: &Path) -> PathBuf {
    let (folder, before) = (tools.join(FOLDER), tools.join(BEFORE));
    if before.is_dir() && !folder.exists() {
        // What cannot be moved stays where it is, for the user.
        let _ = std::fs::rename(before, &folder);
    }
    folder
}

/// Those there are in the tools' folder `tools` for a model that writes one, the newest first; at most
/// ten, and none that the user switched off ([`shelf`]).
pub fn list(tools: &Path) -> Vec<Kept> {
    let files = shelf::files(&folder(tools)).filter(|(_, file)| !shelf::is_off(file));
    let read = files.filter_map(|(name, file)| Kept::read(&name, &file));
    read.take(MOST_LISTED).collect()
}

/// Of `kept`, as [`list`] has them, the first that is for the same work: `wanted` is what it was asked
/// for, or its title is among the words of `wanted` or of the `task` it is of. No more than that is
/// certain without a model.
pub fn fits(kept: &[Kept], wanted: &str, task: &str) -> Option<usize> {
    let same = name_of(&words(wanted));
    kept.iter()
        .position(|one| one.name == same || names(wanted, &one.title) || names(task, &one.title))
}

/// Whether `title` stands in `text` as words of it, however they are written.
fn names(text: &str, title: &str) -> bool {
    let (text, title) = (text.to_lowercase(), title.to_lowercase());
    // Writing without spaces has no ends of words.
    let joins = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() && c.is_ascii());
    let ends = |c: Option<char>, inside: Option<char>| !(joins(c) && joins(inside));
    title.chars().count() > 1
        && text.match_indices(&title).any(|(at, _)| {
            ends(text[..at].chars().next_back(), title.chars().next())
                && ends(
                    text[at + title.len()..].chars().next(),
                    title.chars().next_back(),
                )
        })
}

/// Keeps the policy of `engine` that is over, in the tools' folder `tools`, and the tools it made: of
/// its texts the one that did best ([`Engine::best`]). It takes the place of the one it began from, or of the
/// one for the same words, when it does better, or was changed and did its work where none has a score; the
/// last five of those stay beside it. With `asks` it waits for the user's word instead, with its tools; one
/// of which nothing came does not.
pub fn keep(engine: &Engine, tools: &Path, of: Of, asks: bool) -> std::io::Result<Made> {
    let Of { by, day, .. } = of;
    let by = format!("{by}, {day}");
    let mut made = Made {
        policy: None,
        before: None,
        tools: Vec::new(),
    };
    if !asks {
        let source = engine.source().unwrap_or_default();
        made.tools = tools::keep(source, tools, &format!("{by}, {}", of.task))?;
    }
    let Some((wanted, best)) = of.wanted.zip(engine.best()) else {
        return Ok(made);
    };
    if asks && best.score.is_none() && engine.did.is_none() {
        return Ok(made);
    }
    let folder = folder(tools);
    let there = |name: &str| std::fs::read_to_string(shelf::place(&folder, name, 0)).ok();
    let wanted = words(wanted);
    let from = of
        .from
        .and_then(|name| Some((name.to_string(), there(name)?)));
    let (name, before) = from.map_or_else(
        || {
            let name = name_of(&wanted);
            let before = there(&name);
            (name, before)
        },
        |(name, file)| (name, Some(file)),
    );
    // What the user switched off is nothing to compare with.
    let on = (before.as_ref()).is_some_and(|file| !shelf::is_off(file));
    let before = before.and_then(|file| Kept::read(&name, &file));
    let policy = Kept {
        id: match &before {
            Some(before) => before.id.clone(),
            None => free_id(&folder, &name),
        },
        title: match &before {
            Some(before) => before.title.clone(),
            None => engine.title().unwrap_or_else(|| title_of(&wanted)),
        },
        did: engine
            .shown
            .clone()
            .or(engine.did.clone())
            .map(|did| words(&did)),
        by: words(&by),
        used: Some(day.into()),
        name,
        wanted,
        ..best
    };
    // What was found out on the way is in the later versions, and the best may be the first.
    let found = engine.learned();
    let policy = Kept {
        source: learned::with(policy.source, &found),
        ..policy
    };
    let compared = before.as_ref().filter(|_| on || !asks);
    // Without a score on either side nothing tells which is better: one that was changed since and did its
    // work knows more than the one there is, which the next would have to change again.
    let is_mended = |before: &Kept| {
        let scored = policy.score.is_some() || before.score.is_some();
        !scored && engine.did.is_some() && policy.source != before.source
    };
    if compared.is_some_and(|before| !policy.is_better_than(before) && !is_mended(before)) {
        // It did no better, and what was found out holds for that one too.
        let path = shelf::place(&folder, &policy.name, 0);
        shelf::rewrite(&path, |file| match file.split_once("\n\n") {
            Some((head, source)) => format!("{head}\n\n{}", learned::with(source.into(), &found)),
            None => file.into(),
        })?;
        return Ok(made);
    }
    made.before = before.filter(|_| on);
    if asks {
        let waits = shelf::waits(&folder, &policy.name);
        // One of the same work that is not decided yet, and did better: that one goes on waiting.
        let waiting = std::fs::read_to_string(&waits).ok();
        let waiting = waiting.and_then(|file| Kept::read(&policy.name, &file));
        let waiting = waiting.filter(|waiting| waiting.is_better_than(&policy));
        if waiting.is_none() {
            std::fs::create_dir_all(&folder)?;
            shelf::whole(&waits, &policy.file(), None)?;
        }
        made.policy = Some(waiting.unwrap_or(policy));
    } else {
        let file = shelf::next(&folder, &policy.name, &policy.file())?;
        tools::put(&folder, &policy.name, &file)?;
        made.policy = Some(policy);
    }
    Ok(made)
}

/// The kept policy of this name is begun from on the day `day`. It stays as new or old as it was.
pub fn used(tools: &Path, name: &str, day: &str) -> std::io::Result<()> {
    let path = shelf::place(&folder(tools), name, 0);
    shelf::rewrite(&path, |file| with_line(file, "used", day))
}

/// `file` with this line among those it begins with, in the place of the one there was.
pub(crate) fn with_line(file: &str, what: &str, value: &str) -> String {
    let (head, source) = file.split_once("\n\n").unwrap_or((file, ""));
    let starts = format!("/// {what}: ");
    let mut lines: Vec<&str> = head.lines().collect();
    let line = format!("{starts}{value}");
    match lines.iter().position(|line| line.starts_with(&starts)) {
        Some(at) => lines[at] = &line,
        None => lines.push(&line),
    }
    format!("{}\n\n{source}", lines.join("\n"))
}

/// On one line, as long as it is told.
fn words(text: &str) -> String {
    let one = text.split_whitespace().collect::<Vec<_>>().join(" ");
    one.chars().take(MOST_WORDS).collect()
}

/// A title: these words, or the first of them that there is room for.
pub(crate) fn title(text: &str) -> String {
    let text = words(text);
    let Some((most, next)) = text.char_indices().nth(MOST_TITLE) else {
        return text;
    };
    let cut = &text[..most];
    let whole = cut.rfind(' ').filter(|_| next != ' ');
    whole.map_or(cut, |at| &cut[..at]).trim_end().into()
}

/// A title for one whose writer gave none: what it was asked for, up to where that goes into how.
fn title_of(wanted: &str) -> String {
    let ends = |c: char| "：，。；！？（:,;!?(\n".contains(c);
    let first = wanted
        .split(ends)
        .map(str::trim)
        .find(|part| !part.is_empty());
    title(first.unwrap_or(wanted))
}

/// The name of its file: the words, as far as a file may be called so, and a number for them all, since
/// two may be called alike.
fn name_of(wanted: &str) -> String {
    let word = |c: char| c.is_ascii_alphanumeric();
    let words = wanted.split(|c| !word(c)).filter(|part| !part.is_empty());
    let mut name = words.collect::<Vec<_>>().join("-").to_lowercase();
    name.truncate(40);
    let name = name.trim_matches('-');
    match name.is_empty() {
        true => format!("{:08x}", number(wanted)),
        false => format!("{name}-{:08x}", number(wanted)),
    }
}

/// FNV-1a.
fn number(text: &str) -> u32 {
    text.bytes().fold(0x811c_9dc5_u32, |number, byte| {
        (number ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

/// A name for a file with a policy for these words that no other has.
pub(crate) fn free_name(folder: &Path, wanted: &str) -> String {
    let name = name_of(wanted);
    let free = |name: &String| {
        !shelf::place(folder, name, 0).exists() && !shelf::waits(folder, name).exists()
    };
    let numbered = (2..).map(|n| format!("{name}-{n}"));
    let mut names = std::iter::once(name.clone()).chain(numbered);
    names.find(free).expect("there is always a next number")
}

/// The ids that one of this name may have, the first the one it has where nothing says another.
fn ids(name: &str) -> Vec<String> {
    let digits = format!("{:08x}{:08x}", number(name), number(&format!("{name}.")));
    let from = 0..=digits.len() - ID;
    from.map(|at| digits[at..at + ID].to_string()).collect()
}

/// An id for a new one of this name that no other has.
pub(crate) fn free_id(folder: &Path, name: &str) -> String {
    let taken: Vec<String> = shelf::every(folder).map(|(_, one)| one.id).collect();
    let all = ids(name);
    let free = all.iter().find(|id| !taken.contains(id));
    // With thousands of them every one may be taken: the longest is not.
    free.cloned().unwrap_or_else(|| all.concat())
}

impl Engine {
    /// The title its writer gave its policy: a comment `title: …`, in the first text that has one.
    fn title(&self) -> Option<String> {
        let named = |line: &str| {
            let comment = line.trim_start().strip_prefix("//")?;
            let (what, words) = comment.trim_start_matches('/').split_once(':')?;
            let is = what.trim().eq_ignore_ascii_case("title");
            Some(title(words)).filter(|title| is && !title.is_empty())
        };
        (self.sources.values()).find_map(|source| source.lines().find_map(named))
    }

    /// The text of its policy that is worth most by all the rounds there were, where one has played as
    /// many as two; else the one with the best score; or the last when none had one.
    fn best(&self) -> Option<Kept> {
        let mut played: BTreeMap<u64, Vec<f64>> = BTreeMap::new();
        for (revision, score) in self.scored() {
            played.entry(revision).or_default().push(score);
        }
        let worth = self.worth();
        let judged = worth.iter().filter(|(_, one)| one.rounds >= ROUNDS_TOLD_BY);
        let judged = judged.max_by(|(_, one), (_, other)| one.score.total_cmp(&other.score));
        let scored = self.turns.iter().filter(|turn| turn.best.is_some());
        let scored = scored.max_by(|one, other| {
            let score = |turn: &crate::Turn| turn.best.unwrap_or(f64::NEG_INFINITY);
            score(one).total_cmp(&score(other))
        });
        let revision = match judged {
            Some((revision, _)) => *revision,
            None => scored.or(self.turns.last())?.revision,
        };
        // Gone back to, it ran more than once.
        let first = self.first_of(revision);
        let turns = || (self.turns.iter()).filter(|turn| self.first_of(turn.revision) == first);
        let scores = played.get(&first);
        Some(Kept {
            name: String::new(),
            id: String::new(),
            title: String::new(),
            wanted: String::new(),
            did: None,
            score: turns().filter_map(|turn| turn.best).reduce(f64::max),
            rounds: scores.map_or(0, Vec::len),
            mean: scores.map(|scores| tenth(mean(scores))),
            ran_s: turns().map(|turn| turn.ran_us).sum::<u64>() / 1_000_000,
            by: String::new(),
            used: None,
            changed: self.whys.get(&first).map(|why| words(why)),
            number: None,
            source: self.sources.get(&first)?.clone(),
        })
    }
}
