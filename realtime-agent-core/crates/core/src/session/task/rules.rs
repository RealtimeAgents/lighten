//! What differs between the two kinds of task, by what it is about: an ordinary one, and one the
//! user leaves to itself ([`Config::persistent`]). Each is here once, and whoever does what differs
//! asks this and not which kind it is.

use crate::config::{Config, Limits, TaskLimits};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::session) struct Rules {
    /// The goal is written as a list, which the core keeps, and a `done` ends the task once nothing
    /// is left on it and a look at the screen has borne it out. Otherwise the `done` is believed.
    pub(in crate::session) kept_to_its_list: bool,
    /// What fails is tried again, ever later, or in another way. Otherwise it ends the task.
    pub(in crate::session) tries_again: bool,
    /// The user may be away: a question to them stands beside the work, and what the task can
    /// settle without them it does. Otherwise it waits for their answer.
    pub(in crate::session) goes_on_alone: bool,
    /// What takes the machine from its agents, the user's hand first of all, pauses it. Otherwise
    /// it ends the task, and what the user asks for next is a new one.
    pub(in crate::session) pauses: bool,
    /// It may let go of the machine and wait long: for the clock, a change, something to show.
    pub(in crate::session) waits_long: bool,
}

const ORDINARY: Rules = Rules {
    kept_to_its_list: false,
    tries_again: false,
    goes_on_alone: false,
    pauses: false,
    waits_long: false,
};

const PERSISTENT: Rules = Rules {
    kept_to_its_list: true,
    tries_again: true,
    goes_on_alone: true,
    pauses: true,
    waits_long: true,
};

impl Rules {
    /// Those a task goes by from now on, also one under way: the user turns the switch while it
    /// runs.
    pub(in crate::session) fn of(config: &Config) -> Self {
        match config.persistent {
            true => PERSISTENT,
            false => ORDINARY,
        }
    }
}

impl crate::session::Session {
    /// Of the limits for both kinds of task those that hold now.
    pub(super) fn limits_of<'a>(&self, both: &'a TaskLimits) -> &'a Limits {
        match self.config.persistent {
            true => &both.persistent,
            false => &both.ordinary,
        }
    }

    pub(in crate::session) fn rules(&self) -> Rules {
        Rules::of(&self.config)
    }
}
