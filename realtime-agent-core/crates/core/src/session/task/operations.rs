//! What is done at once, on somebody's word and not towards a goal of the user's: an instant command,
//! what the Live agent does while it talks, the stretch in which a client outside the shell has the
//! mouse and the keyboard. All of it is an operation, one direct action or a run of them. It has a
//! number as a task has, steps and records of its own, and an end; the stop key reaches it.
//!
//! It is over with what it did: no model is asked for it, no team works at it, and nothing waits for
//! it. So it is not in [`Session::task`], stands beside a task under way, which it takes nothing from,
//! and is the same whether tasks are persistent or not. There is one at a time, as there is one mouse:
//! what is begun while one is under way is part of that one.

use ra_protocol::ReceiptStatus;
use ra_words::{Wording, say};
use serde_json::json;
use tokio::time::Instant;

use crate::progress::{Phase, Progress, Step, What};
use crate::session::{Final, Session};
use crate::{StoppedBy, TaskPhase};

/// Who began it.
pub(in crate::session) enum By<'a> {
    User,
    Live,
    /// A client outside the shell, as the gate calls it.
    Client(&'a str),
}

pub(in crate::session) struct Operation {
    pub(in crate::session) id: u64,
    /// The number its steps go by: that of the talk it is part of, or its own.
    shown: u64,
    began: Instant,
    /// How many actions of it were sent.
    actions: u32,
    /// It was to take more than it may ([`crate::Config::task_max_actions`]).
    over_the_most: bool,
}

/// What a client's actions are told that ask for leave to go ([`crate::Outside::MayGo`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leave {
    /// They go, as part of the operation of this number.
    Go { task: u64 },
    /// The work they were for is over, or the client's right to act.
    Over,
    /// With them it would take more than this many, the most it may take in one stretch.
    TooMany { most: u32 },
}

impl Session {
    /// The number of the operation under way. When there is none one begins: `text` says what it is.
    pub(in crate::session) fn operates(&mut self, by: By<'_>, text: &str) -> u64 {
        if let Some(now) = &self.operation {
            return now.id;
        }
        self.next_task += 1;
        let id = self.next_task;
        let talk = matches!(by, By::Live).then(|| self.live_talk(id)).flatten();
        self.operation = Some(Operation {
            id,
            shown: talk.unwrap_or(id),
            began: Instant::now(),
            actions: 0,
            over_the_most: false,
        });
        let by = match by {
            By::User => "user",
            By::Live => "live",
            By::Client(name) => name,
        };
        let from = self.whose.operation_begins(id);
        self.record(json!({
            "kind": "task", "event": "start", "task": id, "what": What::Operation, "by": by, "text": text,
            "from": from,
        }));
        let what = match talk {
            Some(_) => What::Talk,
            None => What::Operation,
        };
        if talk.is_none_or(|talk| talk == id) {
            let text = text.to_string();
            self.operation_step(id, Step::Start { what, text });
        }
        id
    }

    /// The operation of this number, when it is the one under way.
    pub(super) fn operation_of(&mut self, id: u64) -> Option<&mut Operation> {
        self.operation.as_mut().filter(|now| now.id == id)
    }

    /// An action of the operation `id` was sent, if that is what `id` is.
    pub(in crate::session) fn operation_acts(&mut self, id: u64) {
        if let Some(now) = self.operation_of(id) {
            now.actions += 1;
        }
    }

    /// Whether what goes by the number `id`, a task or an operation, has taken as many actions as it
    /// may.
    pub(super) fn has_taken_the_most(&self, id: u64) -> bool {
        match self.operation.as_ref().filter(|now| now.id == id) {
            Some(now) => (self.config.task_max_actions).is_some_and(|most| now.actions >= most),
            None => self.at_most_actions(),
        }
    }

    /// Whether the operation `id`, which would take one action more, may not. Then it ends as
    /// stopped, once those it took have their results.
    pub(in crate::session) fn operation_is_at_most(&mut self, id: u64) -> bool {
        let at_most = self.has_taken_the_most(id);
        if let Some(now) = self.operation_of(id) {
            now.over_the_most |= at_most;
            return at_most;
        }
        false
    }

    /// `actions` of a client's want to go, all at once.
    pub(in crate::session) fn client_may_go(&mut self, actions: u32) -> Leave {
        let most = self.config.task_max_actions;
        let acts = self.client_acts();
        let Some(now) = self.operation.as_mut().filter(|_| acts) else {
            return Leave::Over;
        };
        if let Some(most) = most.filter(|most| now.actions + actions > *most) {
            now.over_the_most = true;
            self.operation_ends();
            return Leave::TooMany { most };
        }
        now.actions += actions;
        Leave::Go { task: now.id }
    }

    /// A step of the operation `id`. The Live agent hears of none: what it does itself it knows.
    pub(in crate::session) fn operation_step(&self, id: u64, step: Step) {
        if let Some(now) = self.operation.as_ref().filter(|now| now.id == id) {
            self.operation_step_as(now.shown, Phase::Running, step);
        }
    }

    fn operation_step_as(&self, task: u64, phase: Phase, step: Step) {
        // The shell's end is gone only when the session is ending.
        let _ = self.steps.send(Progress {
            task,
            core_ms: self.ms(Instant::now()),
            phase,
            step: self.without_passwords(step),
            now: None,
        });
    }

    /// Whether a client outside the shell has the right to act.
    pub(in crate::session) fn client_acts(&self) -> bool {
        self.right.is_an_agent_s() && !self.right_is_ours()
    }

    // ---- its end ----

    /// Ends the operation once nothing of it is under way any more.
    pub(in crate::session) fn mind_the_operation(&mut self) {
        let Some(id) = self.operation.as_ref().map(|now| now.id) else {
            return;
        };
        // What was taken back has its result too: the gate's word of how far it came.
        let mut sent = self.world.actions.values();
        let goes_on = self.client_acts()
            || self.instants_of(id)
            || self.live_does_something()
            || sent.any(|track| track.task == id && track.fin.is_none());
        if !goes_on {
            self.operation_ends();
        }
    }

    /// A task begins, for which the session forgets the actions before it. The operation goes on
    /// with what it has still to send.
    pub(in crate::session) fn operation_forgotten(&mut self) {
        let Some(id) = self.operation.as_ref().map(|now| now.id) else {
            return;
        };
        if self.client_acts() || self.instants_wait(id) {
            return;
        }
        match self
            .world
            .actions
            .values()
            .any(|track| track.task == id && track.open())
        {
            true => {
                let text = say!("end.new_task");
                self.operation_ends_as(TaskPhase::Stopped(StoppedBy::User), text);
            }
            false => self.operation_ends(),
        }
    }

    fn operation_ends(&mut self) {
        let Some(now) = &self.operation else {
            return;
        };
        let (phase, text) = match (now.over_the_most, self.not_carried_out(now.id)) {
            (true, _) => (
                TaskPhase::Stopped(StoppedBy::Limit),
                self.most_actions_in_words(),
            ),
            (_, Some(why)) => (TaskPhase::Failed, why.into()),
            (_, None) if now.actions == 0 => (TaskPhase::Failed, say!("end.nothing_done")),
            _ => (TaskPhase::Done, Wording::default()),
        };
        self.operation_ends_as(phase, text);
    }

    /// Of the actions of the operation `id` the first that was not carried out, with what became of
    /// it.
    fn not_carried_out(&self, id: u64) -> Option<String> {
        let ran = |fin: &Final| fin.status == ReceiptStatus::Applied;
        let first = (self.world.actions.values())
            .filter(|track| track.task == id && !track.fin.as_ref().is_some_and(ran))
            .min_by_key(|track| track.stamps.act_sent);
        first.map(|track| format!("`{}` -> {}", track.line, track.told()))
    }

    /// Ends the operation under way, if there is one, as `phase`, with `text` for the user.
    pub(in crate::session) fn operation_ends_as(&mut self, phase: TaskPhase, text: Wording) {
        let Some(now) = self.operation.take() else {
            return;
        };
        let mut record = json!({
            "kind": "task", "event": "end", "task": now.id, "what": What::Operation,
            "ok": phase == TaskPhase::Done, "text": text,
        });
        let (stopped, phase) = match phase {
            TaskPhase::Stopped(by) => (Some(by), Phase::Stopped),
            TaskPhase::Done => (None, Phase::Done),
            _ => (None, Phase::Failed),
        };
        if let Some(by) = stopped {
            record["stopped"] = json!(by);
        }
        self.record(record);
        self.whose.ends(now.id);
        let end = Step::End {
            text,
            ms: (Instant::now() - now.began).as_millis() as u64,
            actions: now.actions,
            stopped,
        };
        self.operation_step_as(now.shown, phase, end);
    }
}
