//! Whose a record is, known as it is written: of the task or the operation under way, or else of the one
//! that was last. Whoever writes a record need not think of it: [`Session::write`] asks here for each that
//! names no task of its own.
//!
//! What a task begins with stands in the records before it: the user's words as they are heard and whole,
//! what is made of them, what is remembered for them, the talk with Live that ends in a job. All that is a
//! *saying*, which has a number. Its lines are of the one before unless another begins with them, whose
//! start then names the saying. The talk with Live may be about the one before as well: it is of both.
//!
//! [`Session::write`]: super::Session::write

use std::cell::Cell;

use crate::records::Of;

/// What a record is, as far as that tells whose it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Entry {
    /// Whatever the session writes down of what it does. A record nobody thought of here is one of these.
    Own,
    /// What holds for the whole session, and is of no task: it stays when any of them is deleted.
    Session,
    /// What the shell sees and reports.
    Seen,
    /// How things stand on the screen, which the shell says whether or not anybody is at work.
    Stands,
    /// The user's words for the agents: as they are heard, whole, and that nothing more of them comes.
    Words(Heard),
    /// A guess at what they will be, made or dropped while they are heard.
    Guess,
    /// What is said to Live, by Live and about it.
    Live { by_user: bool },
    /// The job that Live hands over, which a task begins with.
    Job,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Heard {
    Part,
    Whole,
    Over,
}

/// What is so at the moment.
#[derive(Debug, Clone, Copy, Default)]
struct Now {
    task: Option<u64>,
    operation: Option<u64>,
    /// Whose it is what says nothing else: the one that began last of those under way, or the last that was.
    of: Option<u64>,
    /// The last task, under way or over.
    last_task: Option<u64>,
    /// The number given last to a task or an operation, and to a saying.
    begun: u64,
    sayings: u64,
    /// What the user is saying to the agents, and to Live since the last task was over.
    words: Option<u64>,
    talk: Option<u64>,
    /// The saying that is whole, in the turn in which it is dealt with.
    whole: Option<u64>,
    /// What there was is being broken off.
    breaks_off: bool,
}

impl Now {
    fn new_saying(&mut self) -> u64 {
        self.sayings += 1;
        self.sayings
    }

    fn line(&mut self, what: Entry) -> Of {
        let (of, last_task) = (self.of, self.last_task);
        // The user speaks to those at the task, whatever is done beside it.
        let spoken_to = self.task.or(of);
        let unless = |after, saying| Of {
            after,
            saying: Some(saying),
            whose: None,
        };
        let idle = self.task.is_none() && self.operation.is_none();
        match what {
            Entry::Words(Heard::Over) => self.words = None,
            Entry::Words(heard) => {
                let saying = self.words.take().unwrap_or_else(|| self.new_saying());
                match heard {
                    Heard::Whole => self.whole = Some(saying),
                    _ => self.words = Some(saying),
                }
                return unless(spoken_to, saying);
            }
            Entry::Job if self.task.is_none() => {
                let saying = self.talk.take().unwrap_or_else(|| self.new_saying());
                (self.talk, self.whole) = (Some(saying), Some(saying));
                return unless(last_task, saying);
            }
            Entry::Live { .. } | Entry::Job => {
                let begins = what == Entry::Live { by_user: true } && self.task.is_none();
                if begins && self.talk.is_none() {
                    self.talk = Some(self.new_saying());
                }
                return Of {
                    // What Live does by itself in between is an operation, and what is said is not of that.
                    whose: last_task,
                    after: None,
                    saying: self.talk,
                };
            }
            Entry::Guess => {
                if let Some(saying) = self.whole.or(self.words) {
                    return unless(spoken_to, saying);
                }
            }
            Entry::Own if !self.breaks_off => {
                if let Some(saying) = self.whole.or(self.words.filter(|_| idle)) {
                    return unless(spoken_to, saying);
                }
            }
            Entry::Session => return Of::default(),
            Entry::Own | Entry::Seen | Entry::Stands => {}
        }
        Of {
            whose: of,
            ..Of::default()
        }
    }

    fn begins(&mut self, id: u64) -> Vec<u64> {
        self.of = Some(id);
        self.begun = id;
        self.whole.take().into_iter().collect()
    }

    fn ends(&mut self, id: u64) {
        if self.operation == Some(id) {
            self.operation = None;
        } else {
            self.task = None;
        }
        // An operation may stand beside a task, which goes on.
        self.of = self.task.or(Some(id));
    }
}

#[derive(Default)]
pub(super) struct Whose(Cell<Now>);

impl Whose {
    fn with<T>(&self, does: impl FnOnce(&mut Now) -> T) -> T {
        let mut now = self.0.get();
        let done = does(&mut now);
        self.0.set(now);
        done
    }

    /// What a record says of whose it is, where it is written now and names this `task` or none.
    pub(super) fn line(&self, what: Entry, task: Option<u64>) -> Of {
        // One that is still to come may not come.
        let begun = task.is_some_and(|task| (1..=self.0.get().begun).contains(&task));
        match begun {
            true => Of::default(),
            false => self.with(|now| now.line(what)),
        }
    }

    /// Neither a task nor an operation is under way.
    pub(super) fn is_nobody_at_work(&self) -> bool {
        let now = self.0.get();
        now.task.is_none() && now.operation.is_none()
    }

    /// A task of this number begins. Returns the sayings it begins with.
    pub(super) fn task_begins(&self, id: u64) -> Vec<u64> {
        self.with(|now| {
            let mut from = now.begins(id);
            // Live may hand a job over while the user still says something to the agents.
            from.extend(now.words.take());
            now.talk = None;
            (now.task, now.last_task) = (Some(id), Some(id));
            from
        })
    }

    /// The same for an operation. What the user is saying meanwhile, to Live or to the agents, is not of it.
    pub(super) fn operation_begins(&self, id: u64) -> Vec<u64> {
        self.with(|now| {
            now.operation = Some(id);
            now.begins(id)
        })
    }

    pub(super) fn ends(&self, id: u64) {
        self.with(|now| now.ends(id));
    }

    /// What was under way is broken off, or no more so: what is written of that is no part of what the user
    /// is saying, though a task begins with it next.
    pub(super) fn breaks_off(&self, on: bool) {
        self.with(|now| now.breaks_off = on);
    }

    /// What came is dealt with: nothing begins any more with words that were whole.
    pub(super) fn turn_ends(&self) {
        self.with(|now| {
            now.whole = None;
            if now.task.is_none() {
                now.of = now.operation.or(now.of);
            }
        });
    }
}
