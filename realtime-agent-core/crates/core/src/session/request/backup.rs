//! A task goes on with its agent's backup model ([`crate::HedgeConfig`]) while the agent's own
//! cannot be reached. When, [`crate::retry`] says, for an ordinary task as for a persistent one.

use std::time::Duration;

use ra_model::Error;
use ra_words::{Wording, say};

use crate::retry::{Again, Trouble, Who};
use crate::session::{Agent, Session};

/// What a request that failed as `error` is to the rule.
pub(in crate::session) fn trouble(error: &Error) -> Trouble {
    match error.lasts() {
        true => Trouble::Unreachable,
        false => Trouble::NoAnswer,
    }
}

impl Agent {
    /// Whether `model` is its backup model, and not its own too.
    pub(in crate::session) fn is_backup(&self, model: &str) -> bool {
        let name = self.backup.as_ref().map(|backup| backup.model.name());
        name == Some(model) && self.model.name() != model
    }
}

impl Session {
    /// The request of an ordinary task's acting agent `i` to `who` failed. Returns what the rule
    /// says of the next, or none when that goes to its backup model at once, which is not the one
    /// that failed.
    pub(in crate::session) fn turns_to_backup(
        &mut self,
        i: usize,
        who: Who,
        error: &Error,
    ) -> Option<Again> {
        let ran = self.task.as_ref().expect("it was made for a task").ran();
        let retry = &mut self.agents[i].mind.retry;
        let again = retry.after(trouble(error), who, ran);
        let turns = (who, again.who) == (Who::Main, Who::Backup)
            && retry.in_a_row() < self.config.retry.in_a_row
            && self.nobody_for(i).is_zero();
        if !turns {
            return Some(again);
        }
        self.agents[i].mind.wakes();
        if again.stands_in {
            self.stands_in(i, &error.words());
        }
        None
    }

    /// The acting agent `i`'s own model failed as `error` while its backup was being asked
    /// beside it, whose reply is read.
    pub(in crate::session) fn own_model_fails(&mut self, i: usize, error: &Error) {
        let ran = self.task.as_ref().expect("it was made for a task").ran();
        if self.agents[i].mind.retry.own_fails(trouble(error), ran) {
            self.stands_in(i, &error.words());
        }
    }

    /// A request of agent `i` to `who` failed as `error`: a provider that wants to be left alone
    /// for long is.
    pub(in crate::session) fn leave_alone(&mut self, i: usize, who: Who, error: &Error) {
        if let Some(wait) = error.long_wait() {
            let until = self.task_ran() + wait;
            self.agents[i].mind.retry.leave_alone(who, until);
        }
    }

    /// For how long nobody can be asked for agent `i`, when it holds the right to act: neither its
    /// own model nor its backup.
    pub(in crate::session) fn nobody_for(&self, i: usize) -> Duration {
        let (retry, ran) = (&self.agents[i].mind.retry, self.task_ran());
        retry.away(retry.who(ran), ran)
    }

    /// Agent `i`'s own model is down, as `why` says: the user is told which one the task goes on
    /// with.
    pub(in crate::session) fn stands_in(&mut self, i: usize, why: &Wording) {
        let backup = self.agents[i].backup.as_ref().expect("the rule names it");
        let text = say!("notice.backup", why = why, model = backup.model.name());
        self.notice(text);
    }
}
