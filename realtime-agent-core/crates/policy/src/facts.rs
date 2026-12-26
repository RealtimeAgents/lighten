//! The facts a policy has read: each answer to a question about the screen, the time or its own
//! actions, and each fact the policy derived from them, with what it rests on. A fact stays until
//! something it rests on changes; then it goes, and so does every fact made from it.

use std::collections::{BTreeSet, HashMap, HashSet};

use ra_protocol::{FrameId, Micros, Rect};
use serde::Serialize;
use serde_json::Value;

/// How many facts are held. A policy that reads another place on every frame, where nothing
/// changes, would gather them without end: over this many, all are read anew.
const FACTS_KEPT: usize = 2000;
/// The most characters of one fact's value, and of all facts, in the words for whoever looks on:
/// the pixels of a line are thousands of numbers.
const MOST_VALUE: usize = 300;
const MOST_TOLD: usize = 6000;

/// Where a fact's value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Source {
    Controls,
    Ocr,
    Pixels,
    Time,
    Receipts,
    /// Made by one of the policy's `fact_` functions from other facts.
    Derived,
}

/// Keys that stand for something a fact can rest on besides other facts.
pub(crate) const TIME: &str = "time";
pub(crate) const FRAME: &str = "frame";
pub(crate) const CONTROLS: &str = "controls";

pub(crate) fn outcome_key(name: &str) -> String {
    format!("outcome:{name}")
}

pub(crate) fn derived_key(name: &str) -> String {
    format!("fact:{name}")
}

#[derive(Debug, Clone)]
pub(crate) struct Fact {
    pub value: Value,
    pub sources: Vec<Source>,
    /// The frame it was read on.
    pub frame: FrameId,
    pub observed_us: Micros,
    /// Where on the screen it rests: for a search, all of the place searched.
    pub rects: Vec<Rect>,
    /// The keys of the facts and other things it was made from.
    pub depends: Vec<String>,
    /// A question it was made from had no answer, or more than one: it is not evidence that
    /// an action worked.
    pub doubtful: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Facts {
    entries: HashMap<String, Fact>,
}

impl Facts {
    pub fn get(&self, key: &str) -> Option<&Fact> {
        self.entries.get(key)
    }

    pub fn put(&mut self, key: String, fact: Fact) {
        self.entries.insert(key, fact);
    }

    /// Lets go of the facts `gone` names and of the facts `rests` says rest on a changed
    /// rectangle, then of every fact made from one that went. Returns every key that went,
    /// with the keys in `gone`.
    pub fn invalidate(
        &mut self,
        mut gone: HashSet<String>,
        rests: impl Fn(&Fact) -> bool,
    ) -> HashSet<String> {
        let direct: Vec<String> = self
            .entries
            .iter()
            .filter(|(key, fact)| gone.contains(*key) || rests(fact))
            .map(|(key, _)| key.clone())
            .collect();
        for key in direct {
            self.entries.remove(&key);
            gone.insert(key);
        }
        loop {
            let next: Vec<String> = self
                .entries
                .iter()
                .filter(|(_, fact)| fact.depends.iter().any(|key| gone.contains(key)))
                .map(|(key, _)| key.clone())
                .collect();
            if next.is_empty() {
                return gone;
            }
            for key in next {
                self.entries.remove(&key);
                gone.insert(key);
            }
        }
    }

    /// Lets go of every fact a function of the policy made, and of every fact made from one.
    pub fn forget_derived(&mut self) {
        let derived = self
            .entries
            .keys()
            .filter(|key| key.starts_with("fact:"))
            .cloned()
            .collect();
        self.invalidate(derived, |_| false);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Between two ticks: evidence is looked up in the one it was read in.
    pub fn tidy(&mut self) {
        if self.entries.len() > FACTS_KEPT {
            self.entries.clear();
        }
    }

    /// Those of the facts `read` that are still held, a line each: the ones the policy derived
    /// first.
    pub fn told(&self, read: &BTreeSet<String>, now_us: Micros) -> String {
        let held = read.iter().filter(|key| self.entries.contains_key(*key));
        let mut keys: Vec<&String> = held.collect();
        keys.sort_by_key(|key| (!key.starts_with("fact:"), key.as_str()));
        let mut told = String::new();
        for (at, key) in keys.iter().enumerate() {
            let fact = &self.entries[*key];
            let value = fact.value.to_string();
            let mut line: String = value.chars().take(MOST_VALUE).collect();
            if line.len() < value.len() {
                line.push_str("...");
            }
            let age_ms = now_us.saturating_sub(fact.observed_us) / 1000;
            let line = format!("{key} = {line} (frame {}, {age_ms} ms ago)\n", fact.frame);
            if told.len() + line.len() > MOST_TOLD {
                told.push_str(&format!("and {} more\n", keys.len() - at));
                break;
            }
            told.push_str(&line);
        }
        told
    }
}

/// The smallest rectangle that holds both.
pub fn around(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect {
        x,
        y,
        w: (a.x + a.w).max(b.x + b.w) - x,
        h: (a.y + a.h).max(b.y + b.h) - y,
    }
}

/// Whether two rectangles share any area.
pub(crate) fn overlaps(a: &Rect, b: &Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}
