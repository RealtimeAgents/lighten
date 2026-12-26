//! What a task may spend, and how many actions it may take, before it ends.

use ra_words::{Wording, say};

use crate::session::Session;
use crate::session::task::breaks::Break;
use crate::{StoppedBy, TaskPhase};

impl Session {
    pub(in crate::session) fn costs(&mut self, usd: f64) {
        self.cost_usd += usd;
        self.config.spent.add(usd);
    }

    pub(in crate::session) fn mind_the_budget(&mut self) {
        let Some(budget) = self.config.budget_usd.filter(|_| self.over_budget()) else {
            return;
        };
        if self.budget.spent() {
            return;
        }
        self.budget.stop();
        self.has_used_up();
        let why = budget_used_up(budget);
        self.break_off(Break::Stop {
            silent: true,
            gate: None,
        });
        self.live_off(ra_protocol::LivePhase::Error, Some(why.clone()));
        self.operation_ends_as(TaskPhase::Failed, why.clone());
        self.end_task(TaskPhase::Failed, why);
    }

    /// Whether the task under way has taken as many actions as the configuration lets a task
    /// take (`task_max_actions`), whichever of its agents or policies took them.
    pub(in crate::session) fn at_most_actions(&self) -> bool {
        let taken = self.task.as_ref().map_or(0, |task| task.actions);
        self.config
            .task_max_actions
            .is_some_and(|most| taken >= most)
    }

    /// The task under way would take one action more than it may: it ends as stopped.
    pub(in crate::session) fn stop_at_most_actions(&mut self) {
        self.ends_at_limit(self.most_actions_in_words());
    }

    pub(in crate::session) fn most_actions_in_words(&self) -> Wording {
        let most = self.config.task_max_actions.unwrap_or_default();
        say!("limit.reached", most = say!("much.actions", count = most))
    }

    /// The task under way reached a limit nobody lets it go past: it ends as stopped, with `text`
    /// for the user, and what is under way is taken back as at any stop: an acting agent's request
    /// is cancelled, and the right to act is given up, which drops what the gate still holds.
    pub(in crate::session) fn ends_at_limit(&mut self, text: Wording) {
        self.has_used_up();
        self.break_off(Break::Halt);
        self.end_task(TaskPhase::Stopped(StoppedBy::Limit), text);
    }

    pub(in crate::session) fn over_budget(&self) -> bool {
        self.config
            .budget_usd
            .is_some_and(|budget| self.config.spent.so_far() >= budget)
    }
}

/// Why nothing more is done, in words for the user.
pub(in crate::session) fn budget_used_up(budget: f64) -> Wording {
    say!("budget.used_up", budget = format!("${budget:.2}"))
}
