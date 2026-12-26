//! What a new task is told of the ones before it in the session: what the user said in each and how
//! it ended, and of the newest what it did last. A follow-up ("the same again", "I meant the other
//! one", "cut the rest as you cut this one") reads as a riddle without them, and a word that speech
//! recognition gets wrong twice is known only from its correction.

use std::collections::VecDeque;
use std::fmt::Write;
use std::time::{Duration, SystemTime};

use crate::config::EarlierTasksConfig;
use crate::records::Forgotten;
use crate::session::Session;

/// How much is told of a task that is not the newest, in characters: what the user said, and how
/// it ended.
const SAID: usize = 300;
const OUTCOME: usize = 400;
/// And of one thing it did.
const STEP: usize = 200;

struct One {
    task: u64,
    said: String,
    outcome: String,
    steps: Vec<String>,
    at: SystemTime,
}

pub(in crate::session) struct Earlier {
    /// Oldest first.
    tasks: VecDeque<One>,
    /// Those of them the user has deleted since: nobody is told of them any more.
    forgotten: Forgotten,
}

impl Earlier {
    pub(in crate::session) fn new(forgotten: Forgotten) -> Self {
        Self {
            tasks: VecDeque::new(),
            forgotten,
        }
    }

    fn known(&self) -> impl Iterator<Item = &One> {
        (self.tasks.iter()).filter(|one| !self.forgotten.has(one.task))
    }

    /// `task`, which the user asked for with `text`, who said `then` while it ran, ended now; it did `steps`
    /// last ([`Session::did_last`]).
    pub(in crate::session) fn ended(
        &mut self,
        task: u64,
        text: &str,
        then: &[String],
        steps: Vec<String>,
        outcome: String,
        at: SystemTime,
    ) {
        let mut said = format!("\"{text}\"");
        for (k, words) in then.iter().enumerate() {
            let and = if k == 0 { ", and then said" } else { "," };
            write!(said, "{and} \"{words}\"").expect("a String takes all");
        }
        self.tasks.push_back(One {
            task,
            said,
            outcome,
            steps,
            at,
        });
    }

    /// Leaves those a task that starts now is told of. Only then: what a task is told stays the
    /// same from its first request to its last, but for one that the user deletes meanwhile.
    pub(in crate::session) fn keep(&mut self, config: EarlierTasksConfig, now: SystemTime) {
        let longest = Duration::from_secs(60 * u64::from(config.minutes));
        // A clock set back since then makes a task look like one to come: it is kept.
        let old = |one: &One| now.duration_since(one.at).is_ok_and(|ago| ago >= longest);
        self.tasks.retain(|one| !self.forgotten.has(one.task));
        while self.tasks.len() > config.count || self.tasks.front().is_some_and(old) {
            self.tasks.pop_front();
        }
    }

    /// Each by itself, oldest first.
    pub(in crate::session) fn all(&self) -> Vec<crate::round::Earlier> {
        let each = self.known().map(|one| crate::round::Earlier {
            said: one.said.clone(),
            outcome: one.outcome.clone(),
            steps: one.steps.clone(),
        });
        each.collect()
    }

    /// The lines before `Task:`; empty when there is nothing to tell.
    pub(in crate::session) fn told(&self) -> String {
        let mut older: Vec<&One> = self.known().collect();
        let Some(newest) = older.pop() else {
            return String::new();
        };
        let line = |said: &str, outcome: &str| format!("the user asked {said}; it ended {outcome}");
        let last = line(&newest.said, &newest.outcome);
        let steps: String = (newest.steps.iter())
            .map(|step| format!("  {step}\n"))
            .collect();
        let did = match steps.is_empty() {
            true => steps,
            false => format!(
                "What it did last, in order, its points in the screenshot's pixels:\n{steps}"
            ),
        };
        if older.is_empty() {
            return format!("Before this task, {last}.\n{did}");
        }
        let mut text = "Before this task, oldest first:\n".to_string();
        for one in older {
            let (said, outcome) = (cut(&one.said, SAID), cut(&one.outcome, OUTCOME));
            text.push_str(&format!("- {}\n", line(&said, &outcome)));
        }
        text.push_str(&format!("- {last}\n{did}"));
        text
    }
}

impl Session {
    /// What the task under way did last, the oldest first: the lines of its actions that were carried
    /// out, their points in pixels. A password is none of it, nor a control's number, which is
    /// another's by the time the next task hears of it.
    pub(in crate::session) fn did_last(&self) -> Vec<String> {
        let done = self.task.iter().flat_map(|task| &task.done);
        let hides = self.records.passwords();
        let told = |line: &String| cut(&ra_commands::unnumbered(&hides.without(line)), STEP);
        done.map(|line| told(line).replace('\n', " ")).collect()
    }
}

pub(in crate::session) fn cut(text: &str, characters: usize) -> String {
    match text.char_indices().nth(characters) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text.to_string(),
    }
}
