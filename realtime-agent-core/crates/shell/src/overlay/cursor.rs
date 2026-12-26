//! The blue cursor: which light is on the pointer. There is always one of the two while the app is on: the
//! strong one while an agent has the mouse, and else the small one. The page draws the strong one by the same
//! rule (`take` in realtime-agent-ui/src/cursor/path.ts): they have to agree, or none is there.

use std::collections::BTreeSet;

use ra_core::PolicyEvent;
use ra_protocol::{Micros, Point};
use serde::Serialize;

use super::card::Seen;

/// How long the big one's window stays when nobody has the mouse any more: the flight back and what is seen
/// where it goes in (`FLY_MS` and `PUFF_MS` of realtime-agent-ui/src/cursor/path.ts), and a margin.
const FLY_BACK_US: Micros = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Glow {
    /// The user wants none.
    None,
    /// A light of the system's own by the pointer: the app is on, and the mouse is the user's.
    Small,
    /// Its page over the whole display: an agent has the mouse, or Live is on.
    Big,
}

#[derive(Debug)]
pub struct Cursor {
    is_wanted: bool,
    /// What has the mouse, by number: tasks, and what Live, a client or an instant command does. Not one that
    /// waits for the user, or for a policy that is only being written.
    works: BTreeSet<u64>,
    /// Those that a policy acts for.
    policies: BTreeSet<u64>,
    live: bool,
    /// All of it ended, and it is back then.
    flies_until: Option<Micros>,
    pub home: Option<Point>,
}

impl Cursor {
    pub fn new(is_wanted: bool) -> Self {
        Self {
            is_wanted,
            works: BTreeSet::new(),
            policies: BTreeSet::new(),
            live: false,
            flies_until: None,
            home: None,
        }
    }

    pub fn take(&mut self, step: &Seen, now: Micros) {
        let task = step.task;
        match step.policy() {
            Some(
                PolicyEvent::Began
                | PolicyEvent::Changed
                | PolicyEvent::Back
                | PolicyEvent::Resumed,
            ) => {
                self.policies.insert(task);
            }
            Some(PolicyEvent::Held | PolicyEvent::Ended) => {
                self.policies.remove(&task);
            }
            Some(PolicyEvent::Better | PolicyEvent::Said) | None => {}
        }
        if !step.is_under_way() {
            self.policies.remove(&task);
        }
        let works = step.has_the_mouse(self.policies.contains(&task));
        self.change(now, |cursor| {
            match works {
                true => cursor.works.insert(task),
                false => cursor.works.remove(&task),
            };
        });
    }

    /// While Live is on it is out.
    pub fn live(&mut self, is_on: bool, now: Micros) {
        self.change(now, |cursor| cursor.live = is_on);
    }

    fn change(&mut self, now: Micros, change: impl FnOnce(&mut Self)) {
        let was_out = self.is_out();
        change(self);
        if was_out && !self.is_out() {
            self.flies_until = Some(now + FLY_BACK_US);
        }
    }

    fn is_out(&self) -> bool {
        self.live || !self.works.is_empty()
    }

    pub fn is_big(&self) -> bool {
        self.is_out() || self.flies_until.is_some()
    }

    pub fn lands(&mut self, now: Micros) {
        self.flies_until.take_if(|until| now >= *until);
    }

    pub fn until(&self) -> Option<Micros> {
        self.flies_until.filter(|_| self.is_wanted)
    }

    pub fn glow(&self) -> Glow {
        match (self.is_wanted, self.is_big()) {
            (false, _) => Glow::None,
            (true, false) => Glow::Small,
            (true, true) => Glow::Big,
        }
    }
}
