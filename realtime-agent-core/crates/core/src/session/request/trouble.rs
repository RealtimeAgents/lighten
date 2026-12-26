//! What keeps the task's model from answering, told as facts ([`Step::Trouble`]) for whoever shows it with
//! the way out of it. An ordinary task whose model there is no way to, as without a network, waits a
//! while and goes on by itself; a persistent one always does ([`crate::session::task::keep_going`]).

use std::time::Duration;

use ra_model::{Error, ErrorKind};
use ra_words::say;
use tokio::time::Instant;

use crate::progress::Step;
use crate::session::{Session, Timer, When};

/// While there is no way to the model it is tried at least this often: a try costs nothing, and the user
/// waits for the network to come back.
const LONGEST_WAIT: Duration = Duration::from_secs(5);

impl Session {
    pub(in crate::session) fn shows_trouble(&mut self, model: &str, error: &Error, waits: bool) {
        let by_plan = self
            .replaced
            .model(model)
            .is_some_and(|model| model.by_plan());
        self.step_now(Step::Trouble {
            what: error.trouble(by_plan),
            model: self.called(model).unwrap_or_else(|| model.into()),
            waits,
            back_s: error.long_wait().map(|wait| wait.as_secs()),
        });
    }

    /// The request of the acting agent `i` of an ordinary task failed as `error`, and the next one would go
    /// out after `wait`: whether the task waits for a way to its model. The user is told once. A team that
    /// has another agent and a backup model are ways of their own to go on.
    pub(in crate::session) fn waits_for_the_way(
        &mut self,
        i: usize,
        error: &Error,
        wait: Duration,
    ) -> bool {
        let team = self.members.on() && self.agents.len() > 1;
        let others = team || self.agents[i].backup.is_some();
        if error.kind != ErrorKind::Unreachable || others {
            return false;
        }
        let now = Instant::now();
        let longest = Duration::from_secs(self.config.retry.away_s);
        let task = self.task.as_mut().expect("the caller saw it");
        let first = task.away_since.is_none();
        let since = *task.away_since.get_or_insert(now);
        if now - since >= longest {
            return false;
        }
        let wait = wait.min(LONGEST_WAIT);
        self.agents[i].mind.next = When::Later {
            at: now + wait,
            changed: None,
        };
        self.after(wait, Timer::Tick);
        if first {
            let model = self.agents[i].model.name().to_string();
            self.shows_trouble(&model, error, true);
            let called = self.called(&model).unwrap_or(model);
            self.notice(say!("notice.no_way", model = called));
        }
        true
    }

    /// The model answered.
    pub(in crate::session) fn reached(&mut self) {
        if let Some(task) = &mut self.task {
            task.away_since = None;
        }
    }
}
