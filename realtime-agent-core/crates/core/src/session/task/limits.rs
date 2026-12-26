//! What a task may use before the user is asked whether it goes on ([`crate::Limits`]): rounds,
//! minutes, money. It is one count for the whole task, whoever works at it, and nothing sets it
//! back but a new task: not the user's words, not the switch between an ordinary and a persistent
//! task, not a change of who works.
//!
//! A round is one decision of whoever works: a reply that is taken up, however many actions it
//! has; a look at a policy that runs, and not what that does; a call of the Live agent's that acts for
//! the task, and not what it says or looks at. A backup, a vote, one that looks on, a finder and a
//! check are none, and what they cost counts all the same.

use std::time::Duration;

use ra_words::{Wording, say};
use serde::{Deserialize, Serialize};

use crate::StoppedBy;
use crate::config::{Limits, TaskLimits};
use crate::session::{Cut, Run, Session, Task, TaskState, Timer, What};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Which {
    Rounds,
    Minutes,
    Usd,
}

/// The limit a task has come to ([`crate::Step::Pause`]).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AtLimit {
    pub which: Which,
    /// As much as it may use.
    #[serde(serialize_with = "whole")]
    pub most: f64,
    /// As much as it has used: more than it may when the user turned Persistent off since, or
    /// when the last request cost more than was left.
    #[serde(serialize_with = "whole")]
    pub used: f64,
    /// How much more Continue gives it, from what it has used.
    #[serde(serialize_with = "whole")]
    pub more: f64,
}

/// A number without a fraction is written as one.
fn whole<S: serde::Serializer>(number: &f64, to: S) -> Result<S::Ok, S::Error> {
    match number.fract() == 0.0 {
        true => to.serialize_u64(*number as u64),
        false => to.serialize_f64(*number),
    }
}

/// What a task has used, and what the user has let it go on to.
#[derive(Default)]
pub(in crate::session) struct Used {
    rounds: u64,
    pub(in crate::session) usd: f64,
    /// How far it may go in all where the user let it go on at a limit, in the set it came to.
    let_go_on: Option<TaskLimits>,
    /// The limit it stands at, and whether that is of the persistent set.
    at: Option<(AtLimit, bool)>,
    /// It ends because nothing is left of what it may use, and not by anybody's hand or word.
    up: bool,
}

impl AtLimit {
    /// Words for the user.
    fn in_words(self) -> Wording {
        let much = |much: f64| match self.which {
            Which::Rounds => say!("much.rounds", count = much.to_string()),
            Which::Minutes => {
                let minutes = (much * 100.0).round() / 100.0;
                say!("time.minutes", count = minutes.to_string())
            }
            Which::Usd => format!("${much:.2}").into(),
        };
        let reached = say!("limit.reached", most = much(self.most));
        match self.which {
            Which::Rounds if self.used > self.most => {
                reached.then(say!("limit.has_had", used = much(self.used)))
            }
            _ => reached,
        }
    }
}

impl Limits {
    /// None without a limit.
    fn most(&self, which: Which) -> Option<f64> {
        let most = match which {
            Which::Rounds => self.rounds,
            Which::Minutes => self.minutes,
            Which::Usd => self.usd,
        };
        most.filter(|most| *most > 0.0)
    }

    fn set(&mut self, which: Which, most: f64) {
        *match which {
            Which::Rounds => &mut self.rounds,
            Which::Minutes => &mut self.minutes,
            Which::Usd => &mut self.usd,
        } = Some(most);
    }
}

impl Task {
    fn used(&self, which: Which) -> f64 {
        match which {
            Which::Rounds => self.used.rounds as f64,
            Which::Minutes => self.ran().as_secs_f64() / 60.0,
            Which::Usd => self.used.usd,
        }
    }

    pub(in crate::session) fn rounds(&self) -> u64 {
        self.used.rounds
    }

    /// The limit it stands at, while it is paused for one.
    pub(in crate::session) fn at_limit(&self) -> Option<AtLimit> {
        self.used.at.map(|(at, _)| at)
    }

    /// Why it stands still or ends at its limit, in words for the user.
    pub(in crate::session) fn limit_in_words(&self) -> Wording {
        (self.at_limit()).map_or(Wording::default(), AtLimit::in_words)
    }
}

impl Session {
    /// Whether agent `i` works at the task when it is asked, and does not only look on.
    pub(in crate::session) fn decides(&self, i: usize) -> bool {
        self.acts_now(i) || self.members.ends(i).is_some()
    }

    /// How much of this `task` may use, and how much more it gets when it has come to that.
    fn allowed(&self, task: &Task, which: Which) -> Option<(f64, f64)> {
        let more = self.limits_of(&self.config.limits).most(which)?;
        let let_go_on = task.used.let_go_on.as_ref();
        let most = let_go_on.and_then(|set| self.limits_of(set).most(which));
        Some((most.unwrap_or(more), more))
    }

    /// The limit of the task under way that `coming` more would go over.
    pub(in crate::session) fn limit(&self, which: Which, coming: u64) -> Option<AtLimit> {
        let task = self.task.as_ref()?;
        if task.state == TaskState::Ended {
            return None;
        }
        let (most, more) = self.allowed(task, which)?;
        let used = task.used(which);
        (used + coming as f64 >= most).then_some(AtLimit {
            which,
            most,
            used,
            more,
        })
    }

    /// The rounds that were begun and are not over: each may still be taken up.
    fn rounds_under_way(&self) -> u64 {
        let runs = self.agents.iter().filter_map(|a| a.mind.run.as_ref());
        runs.filter(|run| run.decides).count() as u64
    }

    /// Whether what was decided last is still being done. What a policy does is none of it.
    fn last_round_is_on(&self) -> bool {
        let id = self.task.as_ref().map(|task| task.id);
        let mut actions = self.world.actions.iter();
        let mut runs = self.agents.iter().filter_map(|a| a.mind.run.as_ref());
        self.rounds_under_way() > 0
            // One that a team thinks up has been counted, and goes on.
            || runs.any(|run| run.thinks.is_some())
            || self.judge_holds()
            || actions.any(|(action, track)| {
                Some(track.task) == id && track.open() && !action.starts_with('p')
            })
    }

    /// Whether one more round may begin. The task that has come to a limit stands still there, or
    /// ends, once the rounds it has had are over.
    pub(in crate::session) fn may_have_a_round(&mut self) -> bool {
        let at = (self.limit(Which::Usd, 0))
            .or_else(|| self.limit(Which::Rounds, self.rounds_under_way()));
        let Some(at) = at else {
            return true;
        };
        if !self.last_round_is_on() {
            self.stands_at(at);
        }
        false
    }

    /// Whether agent `i`, whose turn it is, may be asked now. Whoever only looks on has no rounds,
    /// but what they say costs money.
    pub(in crate::session) fn may_be_asked_now(&mut self, i: usize) -> bool {
        match self.decides(i) {
            true => self.may_have_a_round(),
            false => self.limit(Which::Usd, 0).is_none(),
        }
    }

    /// Whether a reply made beforehand on the user's words may be taken for a round.
    pub(in crate::session) fn has_a_round_left(&self) -> bool {
        self.limit(Which::Usd, 0).is_none() && self.limit(Which::Rounds, 0).is_none()
    }

    /// Time runs also while nobody decides, and money may be spent beside those who do.
    pub(in crate::session) fn mind_the_limits(&mut self) {
        let state = self.task.as_ref().map(|task| task.state);
        if !matches!(state, Some(TaskState::Running | TaskState::Watching { .. })) {
            return;
        }
        let at = self.limit(Which::Minutes, 0);
        let usd = || {
            self.limit(Which::Usd, 0)
                .filter(|_| !self.last_round_is_on())
        };
        if let Some(at) = at.or_else(usd) {
            self.stands_at(at);
        }
    }

    /// The task has come to the limit `at`: the user says whether it goes on. Where nobody could,
    /// it ends.
    pub(in crate::session) fn stands_at(&mut self, at: AtLimit) {
        let persistent = self.config.persistent;
        let task = self.task.as_mut().expect("it came to it");
        task.used.at = Some((at, persistent));
        if self.config.attended {
            self.pause(StoppedBy::Limit);
            return self.browser_stops_at_limit();
        }
        self.ends_at_limit(at.in_words());
    }

    /// The user let the task go on that stood at a limit: it may use as much again of that one.
    pub(super) fn goes_past_the_limit(&mut self) {
        let task = self.task.as_mut().expect("it goes on");
        let Some((at, persistent)) = task.used.at.take() else {
            return;
        };
        let most = task.used(at.which) + at.more;
        let set = task.used.let_go_on.get_or_insert(TaskLimits::NONE);
        let set = match persistent {
            true => &mut set.persistent,
            false => &mut set.ordinary,
        };
        set.set(at.which, most);
    }

    /// Sees to it that the task's time is looked at when it is up: as it begins, as it goes on after
    /// a wait for the user, which is none of its time, and as other limits come to hold.
    pub(in crate::session) fn looks_at_the_time(&self) {
        let Some(task) = &self.task else {
            return;
        };
        if let Some((minutes, _)) = self.allowed(task, Which::Minutes) {
            let left = Duration::from_secs_f64(minutes * 60.0).saturating_sub(task.ran());
            self.after(left, Timer::Tick);
        }
    }

    // ---- what is used ----

    /// The task under way is about to end for that, before what is under way is taken back.
    pub(in crate::session) fn has_used_up(&mut self) {
        if let Some(task) = &mut self.task {
            task.used.up = true;
        }
    }

    /// How a reply that a stop cuts off is told ([`super::breaks::Break::Stop`], `Halt`).
    pub(in crate::session) fn cut_by_a_stop(&self) -> Cut {
        match self.task.as_ref().is_some_and(|task| task.used.up) {
            true => Cut::Over,
            false => Cut::Lost,
        }
    }

    /// The reply `run` is over. It was a round when it was taken up: read to its end, or as far as
    /// something of it was done. One that failed or was taken back before anything came of it is
    /// none.
    pub(in crate::session) fn count_round(&mut self, run: &Run) {
        let did = run.progress
            || (run.cmds.iter()).any(|cmd| matches!(cmd.what, What::Action(_) | What::Fine));
        let taken_back = matches!(
            run.stopped,
            Some(Cut::Changed | Cut::Steered | Cut::Lost | Cut::Over | Cut::Taken)
        );
        if run.decides && (did || !taken_back && run.error.is_none()) {
            self.has_had_a_round(run.call.task);
        }
    }

    /// The task `id` has had one more round.
    pub(in crate::session) fn has_had_a_round(&mut self, id: u64) {
        if let Some(task) = self.task.as_mut().filter(|task| task.id == id) {
            task.used.rounds += 1;
        }
    }

    /// Something asked for the task `id` cost `usd`.
    pub(in crate::session) fn has_cost(&mut self, id: u64, usd: f64) {
        if let Some(task) = self.task.as_mut().filter(|task| task.id == id) {
            task.used.usd += usd;
        }
    }
}
