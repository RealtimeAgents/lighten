//! The list of a persistent task: what is to do, and what is waited for with what to do when it
//! comes. The model makes it from the user's words and changes it with `item` lines
//! ([`ra_commands::goals`]); the core keeps it, so the goal does not hang on how many replies or
//! notes a request still carries.
//!
//! Times are counted from the task's start.

use std::time::Duration;

use ra_commands::goals::Edit;
use ra_words::{Wording, say};

/// The most items that are still to do or waited for: more than this, and the list no longer
/// says what matters now.
pub const MOST_LEFT: usize = 30;

/// How many of the done items, and of the dropped, a request names: the last ones.
const NAMED: usize = 3;

/// How much of an item's words, and of what showed it, a request carries.
const WORDS: usize = 160;
const SEEN: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Still to do, or waited for.
    Open,
    /// What was waited for is here, and what to do then is not done yet.
    Came,
    Done,
    Dropped,
}

#[derive(Debug, Clone)]
struct Item {
    what: String,
    /// What to do when it comes; `None` for something to do now.
    then: Option<String>,
    state: State,
    /// When the state was last told, and what on the screen showed it (why, for a dropped one).
    at: Duration,
    seen: String,
    /// How often what is waited for came and was done, with more of it to come.
    times: u32,
}

impl Item {
    fn new(what: String, then: Option<String>, at: Duration) -> Self {
        Self {
            what,
            then,
            state: State::Open,
            at,
            seen: String::new(),
            times: 0,
        }
    }

    fn left(&self) -> bool {
        matches!(self.state, State::Open | State::Came)
    }

    fn set(&mut self, state: State, seen: String) {
        self.state = state;
        self.seen = seen;
    }
}

/// The list. Items keep their numbers, from 1.
#[derive(Debug, Clone, Default)]
pub struct Goals {
    items: Vec<Item>,
}

/// How the list stands, for the user.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Standing {
    pub done: Vec<String>,
    pub left: Vec<String>,
    /// What the model gave up or found not needed, each with why.
    pub dropped: Vec<String>,
}

impl Goals {
    /// The number of the item still left that `edit` would add once more: a model whose reply was
    /// sent back writes its list again. It may write the item as a request shows it, with the
    /// number before the words; a number that is not that item's own is part of the words.
    pub fn listed(&self, edit: &Edit) -> Option<usize> {
        let (what, then) = match edit {
            Edit::Do(what) => (plain(what), None),
            Edit::Wait { what, then } => (plain(what), Some(plain(then))),
            _ => return None,
        };
        let left = || {
            (1..).zip(&self.items).filter(|(_, item): &(usize, &Item)| {
                item.left() && item.then.as_deref().map(plain) == then
            })
        };
        let same = left().find(|(_, item)| plain(&item.what) == what);
        let (number, _) = same.or_else(|| {
            left().find(|(number, item)| format!("{number} {}", plain(&item.what)) == what)
        })?;
        Some(number)
    }

    /// Carries out one line of the model's; the error is why it changed nothing, in words for
    /// the model. An item that is on the list already is not added again ([`Goals::listed`]).
    pub fn change(&mut self, edit: Edit, at: Duration) -> Result<(), String> {
        if self.listed(&edit).is_some() {
            return Ok(());
        }
        match edit {
            Edit::Do(what) => self.add(Item::new(what, None, at)),
            Edit::Wait { what, then } => self.add(Item::new(what, Some(then), at)),
            Edit::Came { item, seen } => self.moved(item, at, |found| match found.state {
                _ if found.then.is_none() => Err("is not waited for: it is something to do"),
                State::Done | State::Dropped => Err(CLOSED),
                State::Open | State::Came => {
                    found.set(State::Came, seen);
                    Ok(())
                }
            }),
            Edit::Again { item, seen } => self.moved(item, at, |found| {
                match (found.state, &found.then) {
                    (State::Open, None) => return Err("is still to do"),
                    (State::Open | State::Came, _) => found.times += 1,
                    (State::Done | State::Dropped, _) => {}
                }
                found.set(State::Open, seen);
                Ok(())
            }),
            Edit::Done { item, seen } => self.moved(item, at, |found| {
                if found.state == State::Done {
                    return Err("is done already");
                }
                found.set(State::Done, seen);
                Ok(())
            }),
            Edit::Drop { item, why } => self.moved(item, at, |found| {
                if !found.left() {
                    return Err(CLOSED);
                }
                found.set(State::Dropped, why);
                Ok(())
            }),
        }
    }

    fn add(&mut self, item: Item) -> Result<(), String> {
        if self.items.iter().filter(|item| item.left()).count() == MOST_LEFT {
            return Err(format!(
                "the list is full: {MOST_LEFT} items are left; join some, or drop what is not \
                 needed"
            ));
        }
        self.items.push(item);
        Ok(())
    }

    fn moved(
        &mut self,
        number: usize,
        at: Duration,
        change: impl FnOnce(&mut Item) -> Result<(), &'static str>,
    ) -> Result<(), String> {
        let none = self.none(number);
        let item = number.checked_sub(1).and_then(|k| self.items.get_mut(k));
        let item = item.ok_or(none)?;
        change(item).map_err(|why| format!("item {number} {why}"))?;
        item.at = at;
        Ok(())
    }

    /// Why there is no item of this number, in words for the model.
    fn none(&self, number: usize) -> String {
        match self.items.len() {
            0 => "the list has no items yet: add them with `item do` and `item wait`".into(),
            last => format!("there is no item {number}: the list has 1 to {last}"),
        }
    }

    /// The words of item `number`, or why it is none of those still left.
    pub fn words(&self, number: usize) -> Result<&str, String> {
        let item = number.checked_sub(1).and_then(|k| self.items.get(k));
        let item = item.ok_or_else(|| self.none(number))?;
        match item.left() {
            true => Ok(&item.what),
            false => Err(format!("item {number} {CLOSED}")),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// What is still to do or waited for, with its numbers, in one line. Empty when nothing is.
    pub fn left(&self) -> String {
        let left = (1..).zip(&self.items).filter(|(_, item)| item.left());
        let left: Vec<String> = left
            .map(|(number, item)| format!("{number} {}", cut(&item.what, WORDS)))
            .collect();
        left.join("; ")
    }

    /// Whether something is waited for that has not come.
    pub fn waits(&self) -> bool {
        (self.items.iter()).any(|item| item.state == State::Open && item.then.is_some())
    }

    /// Whether something is to be done now, and not only waited for.
    pub fn to_do(&self) -> bool {
        (self.items.iter()).any(|item| {
            item.state == State::Came || item.state == State::Open && item.then.is_none()
        })
    }

    /// When an item was last added or changed; `None` for an empty list.
    pub fn moved_at(&self) -> Option<Duration> {
        self.items.iter().map(|item| item.at).max()
    }

    /// The list as a request carries it `now`: everything that is left, and of the rest how much
    /// there is and the last few. Empty for an empty list. The items of the numbers `watched` say
    /// that the screen is watched for them.
    pub fn text(&self, now: Duration, watched: &[usize]) -> String {
        if self.items.is_empty() {
            return String::new();
        }
        let ago = |item: &Item| short(now.saturating_sub(item.at));
        let mut text = String::from("The task's list:\n");
        for (k, item) in self.items.iter().enumerate().filter(|(_, i)| i.left()) {
            let state = match (item.state, &item.then) {
                (State::Came, _) => format!(
                    "came {} ago ({}), do it now",
                    ago(item),
                    cut(&item.seen, SEEN)
                ),
                (_, Some(_)) => "waiting for".into(),
                (_, None) => "to do".into(),
            };
            text.push_str(&format!("{} {state}: {}", k + 1, cut(&item.what, WORDS)));
            if let Some(then) = &item.then {
                text.push_str(&format!(" -> {}", cut(then, WORDS)));
            }
            match item.state {
                _ if item.times == 0 => {}
                State::Came => text.push_str(&format!(" (done {} before)", times(item))),
                _ => text.push_str(&format!(" (done {}, last {} ago)", times(item), ago(item))),
            }
            if watched.contains(&(k + 1)) {
                text.push_str(" (watched for)");
            }
            text.push('\n');
        }
        for (state, name) in [(State::Done, "Done"), (State::Dropped, "Dropped")] {
            let mut closed: Vec<(usize, &Item)> = (1..)
                .zip(&self.items)
                .filter(|(_, item)| item.state == state)
                .collect();
            if closed.is_empty() {
                continue;
            }
            closed.sort_by_key(|(_, item)| item.at);
            let last: Vec<String> = closed[closed.len().saturating_sub(NAMED)..]
                .iter()
                .map(|(number, item)| {
                    format!(
                        "{number} {} ({})",
                        cut(&item.what, WORDS),
                        cut(&item.seen, SEEN)
                    )
                })
                .collect();
            let count = match (state, closed.len()) {
                (State::Dropped, n) if n <= NAMED => String::new(),
                (_, n) if n <= NAMED => format!(", {n} so far"),
                (_, n) => format!(", {n} so far, the last"),
            };
            text.push_str(&format!("{name}{count}: {}\n", last.join("; ")));
        }
        text
    }

    /// How the list stands, for the user.
    pub fn standing(&self) -> Standing {
        let mut standing = Standing::default();
        for item in &self.items {
            match item.state {
                State::Done => standing.done.push(item.what.clone()),
                State::Dropped => standing
                    .dropped
                    .push(format!("{} ({})", item.what, item.seen)),
                State::Open | State::Came => {
                    let mut words = item.what.clone();
                    if let Some(then) = &item.then {
                        words.push_str(&format!(": {then}"));
                    }
                    if item.times > 0 {
                        words.push_str(&format!(" (done {} so far)", times(item)));
                    }
                    standing.left.push(words);
                }
            }
        }
        standing
    }
}

const CLOSED: &str = "is closed: take it up again with `item again` first";

impl Standing {
    /// In one line, as the end of a task says it. Empty for an empty list.
    pub fn in_words(&self) -> Wording {
        let all = |items: &[String]| {
            let items = items.iter().map(|item| Wording::from(item.as_str()));
            items.reduce(|first, next| say!("text.and", first = first, next = next))
        };
        let parts = [
            all(&self.done).map(|what| say!("end.items_done", what = what)),
            all(&self.left).map(|what| say!("end.items_left", what = what)),
            all(&self.dropped).map(|what| say!("end.items_dropped", what = what)),
        ];
        let parts = parts.into_iter().flatten();
        parts.reduce(Wording::then).unwrap_or_default()
    }
}

fn times(item: &Item) -> String {
    match item.times {
        1 => "1 time".into(),
        n => format!("{n} times"),
    }
}

/// `text` in at most `most` characters.
pub(crate) fn cut(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.into();
    }
    text.chars().take(most - 1).chain(['…']).collect()
}

/// The words of `text` alone, by which two items are the same.
pub(crate) fn plain(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ").to_lowercase()
}

/// A stretch of time in the larger unit that says enough: `45 s`, `12 min`.
pub(crate) fn short(time: Duration) -> String {
    match time.as_secs() {
        s @ 0..=119 => format!("{s} s"),
        s => format!("{} min", s / 60),
    }
}
