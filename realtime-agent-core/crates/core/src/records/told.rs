//! Whose each line of a session's records is: that of a task, or of an operation. The session says it in
//! the line as it writes it (`session/whose.rs` decides), and here alone it is read again. A line has
//!
//! - `task`, where whoever wrote it named the one it is of, or else
//! - `whose`: the one it is of; or `after`: the one it is of unless another begins with it;
//! - `saying`: the number of what the user was saying when it was written. The `start` that this led to has
//!   those numbers, in `from`: their lines are its own. One that has a `whose` as well is of both.
//!
//! One with none of these is of no task: it was written before the first, or holds for the whole session.
//! That the lines say so the first one tells, with [`SAYS_WHOSE`]; files without it are read by
//! `by_order.rs`.

use std::collections::HashMap;
use std::ops::Range;

use serde::Deserialize;
use serde_json::{Value, json};

/// The field of a session's first record that tells it.
pub(crate) const SAYS_WHOSE: &str = "says_whose";

/// What a record says of whose it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Of {
    pub(crate) whose: Option<u64>,
    pub(crate) after: Option<u64>,
    pub(crate) saying: Option<u64>,
}

impl Of {
    pub(crate) fn put(self, record: &mut Value) {
        let Self {
            whose,
            after,
            saying,
        } = self;
        for (field, number) in [("whose", whose), ("after", after), ("saying", saying)] {
            if let Some(number) = number {
                record[field] = json!(number);
            }
        }
    }
}

/// One line of the records.
pub(crate) struct Line {
    pub(crate) at: Range<usize>,
    pub(crate) of: Option<u64>,
    /// It may be about this one too: it goes when either goes.
    pub(crate) also: Option<u64>,
}

/// Whose each line of the records is.
pub(crate) struct Told {
    pub(crate) lines: Vec<Line>,
    /// The tasks and operations in the order they began.
    pub(crate) begun: Vec<u64>,
    /// The last task, where it has no end.
    pub(crate) open: Option<u64>,
}

/// What of a line tells whose it is.
#[derive(Default, Deserialize)]
struct Says {
    #[serde(default)]
    kind: Value,
    #[serde(default)]
    event: Value,
    #[serde(default)]
    what: Value,
    #[serde(default)]
    task: Value,
    #[serde(default)]
    from: Value,
    whose: Option<u64>,
    after: Option<u64>,
    saying: Option<u64>,
}

impl Says {
    fn read(line: &str) -> Option<Self> {
        // Most lines, a session's frames, end with it and say no more: they are not read as JSON.
        let end = line.trim_end().strip_suffix('}');
        let whose = end.and_then(|end| end.rsplit_once(",\"whose\":"));
        let says_more = || line.contains("\"saying\":") || line.contains("\"task\":");
        match whose.and_then(|(_, whose)| whose.parse().ok()) {
            Some(whose) if !says_more() => Some(Self {
                whose: Some(whose),
                ..Self::default()
            }),
            _ => serde_json::from_str(line).ok(),
        }
    }
}

impl Told {
    pub(crate) fn read(text: &str) -> Self {
        let first = text.lines().next().unwrap_or_default();
        let first: Value = serde_json::from_str(first).unwrap_or_default();
        if first[SAYS_WHOSE] != true {
            return super::by_order::read(text);
        }
        let mut told = Self {
            lines: Vec::new(),
            begun: Vec::new(),
            open: None,
        };
        // What each saying led to.
        let mut led_to: HashMap<u64, u64> = HashMap::new();
        let mut all: Vec<Option<Says>> = Vec::new();
        let mut at = 0;
        for line in text.split_inclusive('\n') {
            let here = at..at + line.len();
            at = here.end;
            let says = Says::read(line);
            if let Some(says) = says.as_ref().filter(|says| says.kind == "task")
                && let Some(task) = says.task.as_u64()
            {
                if says.event == "start" {
                    told.begun.push(task);
                    let from = says.from.as_array().into_iter().flatten();
                    led_to.extend(from.filter_map(Value::as_u64).map(|saying| (saying, task)));
                    if says.what != "operation" {
                        told.open = Some(task);
                    }
                } else if says.event == "end" && told.open == Some(task) {
                    told.open = None;
                }
            }
            all.push(says);
            told.lines.push(Line {
                at: here,
                of: None,
                also: None,
            });
        }
        let mut before = None;
        for (line, says) in told.lines.iter_mut().zip(all) {
            line.of = match says {
                Some(says) => {
                    let led_to = says.saying.and_then(|saying| led_to.get(&saying)).copied();
                    line.also = says.whose.filter(|_| led_to.is_some());
                    let known = says.whose.or(says.after);
                    // A guess at what the user is saying names the task to come, which may not come. 0 is none.
                    let named = says.task.as_u64().filter(|task| *task > 0);
                    let named = named.filter(|task| known.is_none() || told.begun.contains(task));
                    led_to.or(named).or(known)
                }
                // It was cut off with the app.
                None => before,
            };
            before = line.of;
        }
        told
    }

    pub(crate) fn under_way(&self) -> Option<u64> {
        self.open
    }

    /// Where the lines of these tasks are, in their order.
    pub(crate) fn lines_of(&self, these: impl Fn(u64) -> bool) -> Vec<Range<usize>> {
        self.found(|line| line.of.is_some_and(&these))
    }

    /// The same with those that may be about them too: what goes with them.
    pub(crate) fn lines_with(&self, these: impl Fn(u64) -> bool) -> Vec<Range<usize>> {
        self.found(|line| line.of.is_some_and(&these) || line.also.is_some_and(&these))
    }

    fn found(&self, these: impl Fn(&Line) -> bool) -> Vec<Range<usize>> {
        let mut found: Vec<Range<usize>> = Vec::new();
        for Line { at: line, .. } in self.lines.iter().filter(|line| these(line)) {
            match found.last_mut().filter(|last| last.end == line.start) {
                Some(last) => last.end = line.end,
                None => found.push(line.clone()),
            }
        }
        found
    }
}
