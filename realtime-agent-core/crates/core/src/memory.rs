//! What the user wants kept beyond a task: short sentences of their world, such as "Dana is my
//! manager" or "Mail means Outlook in the browser". They are in one file beside the configuration
//! ([`ra_protocol::app_files::AppFile::Memory`]), a line each, and nowhere else. Who may put one there, and when, is the session's
//! (`session/task/memory.rs`) and the user's own on the page for it; here is what one may be, how the
//! file is kept, and which go with a task when there are many.
//!
//! Which go with a task is told from words alone, so that anybody can see why: no model is asked
//! and nothing beside the file has to be kept up to date.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use ra_model::Hides;
use ra_words::{Wording, say};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use unicode_segmentation::UnicodeSegmentation;

/// The most characters of one: a sentence or two.
pub const MOST: usize = 300;
/// How many characters of the request it came from are kept with it.
const TASK: usize = 120;

/// The words that say a text holds a password, or with a number beside them a code or a card's
/// number. [`crate::MemoryConfig::never`] adds to the first.
static WORDS: LazyLock<Words> =
    LazyLock::new(|| serde_json::from_str(include_str!("memory.json")).expect("it is the app's"));

#[derive(Deserialize)]
struct Words {
    secret: HashMap<String, Vec<String>>,
    secret_with_a_number: HashMap<String, Vec<String>>,
    /// The words that turn what is said into its opposite.
    not: HashMap<String, Vec<String>>,
    /// Those that a text may have beyond the user's own and still be theirs: single characters where a
    /// script puts no spaces between words. A short word needs no place here.
    adds_nothing: HashMap<String, Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Memory {
    /// No other in the file has it.
    pub id: u64,
    pub text: String,
    /// It goes with every task: a wish about how things are done, not a fact that some tasks need.
    #[serde(default)]
    pub always: bool,
    /// Off, no model is told of it.
    #[serde(default = "on")]
    pub on: bool,
    /// The day it was kept, or its text changed.
    pub made: String,
    /// What the user had asked for then. None for one they wrote themselves.
    #[serde(default)]
    pub task: Option<String>,
    /// How many tasks it fitted that it went with, and the day of the last.
    #[serde(default)]
    pub used: u32,
    #[serde(default)]
    pub last: Option<String>,
}

fn on() -> bool {
    true
}

/// One that is on, as a team is told it ([`crate::round::Info::memories`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    /// The number a model calls it by.
    pub number: u64,
    pub text: String,
    pub always: bool,
    pub made: String,
    pub used: u32,
    /// It goes with this task, as [`choose`] has it.
    pub told: bool,
}

/// What nobody but the user may add to: a text to keep.
#[derive(Debug, Clone, Default)]
pub struct New {
    pub text: String,
    pub always: bool,
    pub task: Option<String>,
}

/// What is known of secrets where a text is looked at.
#[derive(Clone, Copy, Default)]
pub struct Secrets<'a> {
    /// The passwords typed in the session.
    pub typed: Option<&'a Hides>,
    /// The words the configuration adds.
    pub words: &'a [String],
}

/// All there are, in the order they were kept; none without the file.
pub fn all(file: &Path) -> Result<Vec<Memory>, Wording> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(unread(file, error)),
    };
    let lines = text.lines().enumerate();
    lines
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(at, line)| {
            serde_json::from_str(line).map_err(|error| {
                say!(
                    "memory.unread_line",
                    file = file.display().to_string(),
                    line = at + 1,
                    why = error.to_string()
                )
            })
        })
        .collect()
}

fn unread(file: &Path, error: std::io::Error) -> Wording {
    format!("{}: {error}", file.display()).into()
}

/// Reads the file, has `change` made to what is in it, and writes it whole or not at all. One that
/// does not read is left as it is. `change` is given the number that a new one gets.
fn change<T>(
    file: &Path,
    change: impl FnOnce(&mut Vec<Memory>, u64) -> Result<T, Wording>,
) -> Result<T, Wording> {
    // One at a time: a session and the page for it are in one process. The highest number each file has
    // had in it: none is given twice, for a card or a model may still go by it when its text is gone.
    static HIGHEST: LazyLock<Mutex<HashMap<PathBuf, u64>>> = LazyLock::new(Mutex::default);
    let mut highest = HIGHEST.lock().expect("no holder panics");
    let mut memories = all(file)?;
    let before = memories.clone();
    let highest = highest.entry(file.into()).or_default();
    *highest = memories.iter().map(|one| one.id).fold(*highest, u64::max);
    let done = change(&mut memories, *highest + 1)?;
    if memories != before {
        write(file, &memories)?;
    }
    *highest = memories.iter().map(|one| one.id).fold(*highest, u64::max);
    Ok(done)
}

fn write(file: &Path, memories: &[Memory]) -> Result<(), Wording> {
    if memories.is_empty() {
        return std::fs::remove_file(file).map_err(|error| unread(file, error));
    }
    let lines = memories.iter().map(|memory| {
        let line = serde_json::to_string(memory).expect("plain JSON");
        format!("{line}\n")
    });
    crate::classes::files::write(file, &lines.collect::<String>()).map_err(Wording::from)
}

/// `text` as it is kept, or why it is not.
fn fits(text: &str, secrets: Secrets) -> Result<String, Wording> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    // One sentence, that stands in a list: a full stop after an address reads as a part of it.
    let text = text.trim_end_matches(['.', '。']).to_string();
    if text.is_empty() {
        return Err(say!("memory.empty"));
    }
    if text.chars().count() > MOST {
        return Err(say!("memory.long", most = MOST));
    }
    match is_secret(&text, secrets) {
        true => Err(say!("memory.secret")),
        false => Ok(text),
    }
}

/// The one that says the same as `text`.
pub fn same<'a>(memories: &'a [Memory], text: &str) -> Option<&'a Memory> {
    let words = |text: &str| words(text).map(|word| word.text).collect::<Vec<_>>();
    let wanted = words(text);
    memories.iter().find(|one| words(&one.text) == wanted)
}

/// What is kept of the request that one came from.
fn source(task: &str) -> String {
    let line = task.split_whitespace().collect::<Vec<_>>().join(" ");
    crate::goals::cut(&line, TASK)
}

/// Keeps `new` from `day` on.
pub fn add(file: &Path, new: New, day: &str, secrets: Secrets) -> Result<Memory, Wording> {
    let text = fits(&new.text, secrets)?;
    change(file, |memories, number| {
        if same(memories, &text).is_some() {
            return Err(say!("memory.there"));
        }
        let task = new.task.filter(|task| !is_secret(task, secrets));
        let task = task.map(|task| source(&task));
        let memory = Memory {
            id: number,
            text,
            always: new.always,
            on: true,
            made: day.into(),
            task,
            used: 0,
            last: None,
        };
        memories.push(memory.clone());
        Ok(memory)
    })
}

/// What the user changes about one; what is None stays.
#[derive(Debug, Default, Deserialize)]
pub struct Change {
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub always: Option<bool>,
    #[serde(default)]
    pub on: Option<bool>,
}

pub fn set(
    file: &Path,
    id: u64,
    to: Change,
    day: &str,
    secrets: Secrets,
) -> Result<Memory, Wording> {
    let text = to.text.map(|text| fits(&text, secrets)).transpose()?;
    change(file, |memories, _| {
        if let Some(text) = &text
            && same(memories, text).is_some_and(|one| one.id != id)
        {
            return Err(say!("memory.there"));
        }
        let one = memories.iter_mut().find(|one| one.id == id);
        let one = one.ok_or_else(|| say!("memory.gone"))?;
        if let Some(text) = text.filter(|text| *text != one.text) {
            (one.text, one.made) = (text, day.into());
        }
        one.always = to.always.unwrap_or(one.always);
        one.on = to.on.unwrap_or(one.on);
        Ok(one.clone())
    })
}

/// Deletes them, and returns those that were there.
pub fn remove(file: &Path, ids: &[u64]) -> Result<Vec<Memory>, Wording> {
    change(file, |memories, _| {
        Ok(memories
            .extract_if(.., |one| ids.contains(&one.id))
            .collect())
    })
}

/// Puts one that was deleted where it was; as the newest, where another has its number by now.
pub fn put_back(file: &Path, mut memory: Memory) -> Result<(), Wording> {
    change(file, |memories, number| {
        if same(memories, &memory.text).is_some() {
            return Ok(());
        }
        if memories.iter().any(|one| one.id == memory.id) {
            memory.id = number;
        }
        let at = memories.partition_point(|one| one.id < memory.id);
        memories.insert(at, memory);
        Ok(())
    })
}

/// Makes `kept` what it was `before` it was kept: gone, where it was not there. One that the user
/// deleted or wrote otherwise since is as they want it.
pub fn take_back(file: &Path, kept: &Memory, before: Option<&Memory>) -> Result<(), Wording> {
    change(file, |memories, _| {
        let is = |one: &Memory| one.id == kept.id && one.text == kept.text;
        let at = memories.iter().position(is);
        let at = at.ok_or_else(|| say!("memory.gone"))?;
        match before {
            Some(before) => (memories[at].on, memories[at].always) = (before.on, before.always),
            None => drop(memories.remove(at)),
        }
        Ok(())
    })
}

/// What came from these requests says so no more: they have a password in them, or are deleted.
pub fn without_source(file: &Path, tasks: &[impl AsRef<str>]) -> Result<(), Wording> {
    let sources: Vec<String> = tasks.iter().map(|task| source(task.as_ref())).collect();
    change(file, |memories, _| {
        for one in memories {
            one.task.take_if(|task| sources.contains(task));
        }
        Ok(())
    })
}

/// The user had these lines of a session's records deleted, and so the tasks they are of: what was
/// remembered in one of them stays, and says no more that it is from there.
pub fn tasks_deleted(lines: &str) -> Result<(), Wording> {
    let (mut files, mut tasks) = (BTreeSet::new(), Vec::new());
    let says = |line: &&str| line.contains("\"kept\"") || line.contains("\"start\"");
    for line in lines.lines().filter(says) {
        let record: Value = serde_json::from_str(line).unwrap_or_default();
        let text = |key: &str| record[key].as_str().map(str::to_string);
        match (record["kind"].as_str(), record["event"].as_str()) {
            (Some("memory"), Some("kept")) => files.extend(text("file")),
            (Some("task"), Some("start")) => tasks.extend(text("text")),
            _ => {}
        }
    }
    (files.iter()).try_for_each(|file| without_source(Path::new(file), &tasks))
}

/// They went with a task of this day that they fitted.
pub fn went(file: &Path, ids: &[u64], day: &str) -> Result<(), Wording> {
    change(file, |memories, _| {
        for one in memories.iter_mut().filter(|one| ids.contains(&one.id)) {
            one.used += 1;
            one.last = Some(day.into());
        }
        Ok(())
    })
}

// ---- which go with a task ----

/// Which of `memories` go with a task that is about `about`, the user's words and the name of the
/// app in front: all of them while they take no more than `tokens`; else those that go with every
/// task, then those that fit it, the best first, then the others, those kept or used last first and of
/// them the ones used most, for as long as there is room. Each with whether it fits. In the order
/// they were kept.
pub fn choose<'a>(memories: &'a [Memory], about: &str, tokens: usize) -> Vec<(&'a Memory, bool)> {
    let wanted: Vec<Word> = words(about).collect();
    let each: Vec<Vec<Word>> = memories
        .iter()
        .map(|one| words(&one.text).collect())
        .collect();
    // A word counts for more the fewer of them have it: "from" says little where ten do.
    let shares = |own: &[Word]| -> f64 {
        let shared = own
            .iter()
            .filter(|word| wanted.iter().any(|one| one.meets(word)));
        let have = |word: &Word| each.iter().filter(|own| own.contains(word)).count();
        shared.map(|word| 1.0 / have(word) as f64).sum()
    };
    let mut all: Vec<(usize, &Memory, f64)> = memories
        .iter()
        .enumerate()
        .filter(|(_, one)| one.on)
        .map(|(at, one)| (at, one, shares(&each[at])))
        .collect();
    let lately = |one: &Memory| one.last.clone().max(Some(one.made.clone()));
    if all.iter().map(|(_, one, _)| takes(one)).sum::<usize>() > tokens {
        all.sort_by(|(at, one, shares), (other_at, other, others)| {
            (other.always.cmp(&one.always))
                .then(others.total_cmp(shares))
                .then_with(|| lately(other).cmp(&lately(one)))
                .then(other.used.cmp(&one.used))
                .then(other_at.cmp(at))
        });
        let mut left = tokens;
        all.retain(|(_, one, _)| {
            let room = takes(one) <= left;
            left -= if room { takes(one) } else { 0 };
            room
        });
        all.sort_by_key(|(at, ..)| *at);
    }
    let fits = |(_, one, shares): (usize, &'a Memory, f64)| (one, one.always || shares > 0.0);
    all.into_iter().map(fits).collect()
}

/// About how many tokens its line takes.
fn takes(memory: &Memory) -> usize {
    let (ascii, others): (Vec<char>, Vec<char>) = memory.text.chars().partition(char::is_ascii);
    ascii.len().div_ceil(4) + others.len() + 4
}

/// What a task is told of these, before anything else; nothing where there are none.
pub fn told<'a>(memories: impl IntoIterator<Item = (u64, &'a str)>) -> String {
    let lines: String = (memories.into_iter())
        .map(|(id, text)| format!("  {id}: {text}\n"))
        .collect();
    match lines.is_empty() {
        true => lines,
        false => format!(
            "The user's memory: facts and wishes of their own that they had you keep before this \
             task, each with its number, the newest last. Where the task says otherwise, the task \
             counts; and what is here may be out of date.\n{lines}"
        ),
    }
}

// ---- words ----

/// A word of a text, to be found again in another.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Word {
    text: String,
    /// It says something by itself: it is no short word such as "is" or "the".
    says: bool,
    /// Two characters that follow each other, where a script puts no spaces between words.
    pair: bool,
    /// A text that has it is the user's only if they said it: as [`Word::says`], and also a short one
    /// of a script without capital letters, which would tell a name.
    must: bool,
}

/// The fewest letters of a word that says something by itself, and of one that is found in the
/// beginning of a longer one: "report" in "reports".
const SAYS: usize = 4;

impl Word {
    /// Whether one of both is found where the other is wanted.
    fn meets(&self, other: &Self) -> bool {
        let (a, b) = (&self.text, &other.text);
        let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
        let begins = short.chars().count() >= SAYS && long.starts_with(&**short);
        (self.says || other.says) && (short == long || begins)
    }
}

/// The words of `text` in small letters. Where a script puts no spaces between them, such as
/// Chinese, two characters that follow each other are one. A short one says something when it is
/// written as a name ("write to Bob") or has a digit.
fn words(text: &str) -> impl Iterator<Item = Word> {
    let mut found = Vec::new();
    // The last character of a script without spaces, and where it ends.
    let mut before: Option<(&str, usize)> = None;
    for (first, (at, word)) in text.unicode_word_indices().enumerate() {
        let one = word.chars().next().expect("a word has a character");
        if !one.is_ascii()
            && word.chars().count() == 1
            && !one.is_lowercase()
            && !one.is_uppercase()
        {
            if let Some((last, _)) = before.filter(|(_, end)| *end == at) {
                found.push(Word {
                    text: format!("{last}{word}"),
                    says: true,
                    pair: true,
                    must: true,
                });
            }
            before = Some((word, at + word.len()));
            continue;
        }
        let named = first > 0 && one.is_uppercase() || word.contains(|c: char| c.is_ascii_digit());
        let says = named || word.chars().count() >= SAYS;
        found.push(Word {
            says,
            must: says || !one.is_lowercase() && !one.is_uppercase(),
            pair: false,
            text: word.to_lowercase(),
        });
    }
    found.into_iter()
}

/// How much of a text is in the user's own words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whose {
    /// At least half of its words and all that say something, its numbers and addresses whole, and a
    /// "not" where the user had one and nowhere else.
    Theirs,
    /// Some: it may be about what they said.
    Partly,
    /// None that says anything.
    Nobodys,
}

/// Whose words `text` is, where the user said `said`. What a page or a mail says is in none of
/// them, so this is what keeps it from being remembered as if the user had asked for it.
pub fn whose(text: &str, said: &str) -> Whose {
    let theirs: Vec<Word> = words(said).collect();
    let own: Vec<Word> = words(text).collect();
    // "Is" and "the" are in what anybody says.
    if !(own.iter()).any(|word| theirs.iter().any(|one| one.meets(word))) {
        return Whose::Nobodys;
    }
    let lower = said.to_lowercase();
    let (theirs, others): (Vec<&Word>, Vec<&Word>) = own
        .iter()
        .partition(|word| (theirs.iter()).any(|one| one.text == word.text || one.meets(word)));
    // "Send it to Evan" is not "send it to Dana", though all but one are theirs.
    let counts = |word: &&Word| match word.pair {
        true => (word.text.chars()).any(|c| !lower.contains(c) && !adds_nothing(&c.to_string())),
        false => word.must && !adds_nothing(&word.text),
    };
    // An address or a number is right or wrong as a whole.
    let exact = |word: &str| word.contains(|c: char| c.is_ascii_digit() || "@/\\".contains(c));
    let mut exact = text
        .split_whitespace()
        .filter(|word| exact(word))
        .map(|word| {
            let around = |c: char| !c.is_alphanumeric();
            word.trim_matches(around).to_lowercase()
        });
    let is = theirs.len() >= others.len()
        && !others.iter().any(counts)
        && exact.all(|word| stands_in(&lower, &word))
        && says_not_alike(text, said);
    if is { Whose::Theirs } else { Whose::Partly }
}

fn adds_nothing(word: &str) -> bool {
    let mut all = WORDS.adds_nothing.values().flatten();
    all.any(|one| one == word)
}

/// Whether `part` is in `text` and not within a longer number or address: "12" is not in "12.50".
fn stands_in(text: &str, part: &str) -> bool {
    fn goes_on(mut beside: impl Iterator<Item = char>) -> bool {
        let is = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
        let next = beside.next();
        let joins = next.is_some_and(|c| ".,:/\\-_@+%#".contains(c));
        is(next) || joins && is(beside.next())
    }
    text.match_indices(part).any(|(at, _)| {
        let (before, after) = (&text[..at], &text[at + part.len()..]);
        !goes_on(before.chars().rev()) && !goes_on(after.chars())
    })
}

/// Whether each part of `text` says "not" where what the user said of it does, and only there. Of
/// what they said more than once the last counts.
fn says_not_alike(text: &str, said: &str) -> bool {
    let says_not = |part: &str| {
        let part = part.to_lowercase();
        (WORDS.not.values().flatten()).any(|word| says(&part, word))
    };
    let said: Vec<(String, Vec<Word>)> = parts(said);
    parts(text).iter().all(|(part, own)| {
        let shares = |theirs: &[Word]| {
            let has = |word: &&Word| theirs.iter().any(|one| one.meets(word));
            own.iter().filter(has).count()
        };
        let nearest = said.iter().max_by_key(|(_, theirs)| shares(theirs));
        nearest
            .is_none_or(|(theirs, words)| shares(words) == 0 || says_not(part) == says_not(theirs))
    })
}

/// The parts of what is said, between its marks, each with its words. One of less than three words is
/// one with what follows: "never, ever do it".
fn parts(text: &str) -> Vec<(String, Vec<Word>)> {
    let mut parts: Vec<(String, Vec<Word>)> = Vec::new();
    for part in text.split([
        '.', '!', '?', ';', ',', ':', '\n', '。', '！', '？', '；', '，', '：', '、',
    ]) {
        match parts.last_mut().filter(|(_, words)| words.len() < 3) {
            Some((last, its)) => {
                *last = format!("{last} {part}");
                its.extend(words(part));
            }
            None => parts.push((part.into(), words(part).collect())),
        }
    }
    parts
}

// ---- secrets ----

/// Whether `text` may hold a password, a card's number, a code or a key.
fn is_secret(text: &str, secrets: Secrets) -> bool {
    let lower = text.to_lowercase();
    let named = |words: &HashMap<String, Vec<String>>| {
        words.values().flatten().any(|word| says(&lower, word))
    };
    let number = text.contains(|c: char| c.is_ascii_digit());
    secrets.typed.is_some_and(|typed| typed.are_in(text))
        || named(&WORDS.secret)
        || secrets
            .words
            .iter()
            .any(|word| says(&lower, &word.to_lowercase()))
        || number && named(&WORDS.secret_with_a_number)
        || has_card_number(text)
        || text.split_whitespace().any(is_key)
}

/// Whether `text` has `phrase` as words of their own, both in small letters. In a script without
/// spaces nothing tells where a word ends.
fn says(text: &str, phrase: &str) -> bool {
    let spaced = |c: Option<char>| c.is_some_and(char::is_lowercase);
    let (first, last) = (phrase.chars().next(), phrase.chars().next_back());
    text.match_indices(phrase).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + phrase.len()..].chars().next();
        !(spaced(first) && spaced(before) || spaced(last) && spaced(after))
    })
}

/// How many digits a payment card's number has.
const CARD: std::ops::RangeInclusive<usize> = 13..=19;

/// Whether a payment card's number is in `text`, with spaces or dashes in it or without. What stands
/// beside it is none of it: the month it is valid to, and the code. A number that begins with a plus
/// is a telephone's.
fn has_card_number(text: &str) -> bool {
    let apart = |c: char| !(c.is_ascii_digit() || " -+".contains(c));
    text.split(apart).any(|run| {
        let run = run.split('+').next().expect("there is a first");
        let groups = run.split([' ', '-']).filter(|group| !group.is_empty());
        let groups: Vec<&str> = groups.collect();
        (0..groups.len()).any(|from| {
            let mut digits = String::new();
            let mut longer = groups[from..].iter().map_while(|group| {
                digits.push_str(group);
                (digits.len() <= *CARD.end()).then(|| is_card_number(&digits))
            });
            longer.any(|is| is)
        })
    })
}

/// Whether the last of these digits is the right one after the others (Luhn's, as all payment cards
/// have it).
fn is_card_number(digits: &str) -> bool {
    let digits = digits.chars().filter_map(|c| c.to_digit(10)).rev();
    let sum: u32 = (digits.clone().enumerate())
        .map(|(at, digit)| match at % 2 {
            0 => digit,
            _ => digit * 2 / 10 + digit * 2 % 10,
        })
        .sum();
    CARD.contains(&digits.count()) && sum.is_multiple_of(10)
}

/// A long run of letters and digits as services give them out. An address has other signs in it.
fn is_key(word: &str) -> bool {
    let word = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    word.len() >= 20
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
        && word.contains(|c: char| c.is_ascii_digit())
        && word.contains(|c: char| c.is_ascii_alphabetic())
}
