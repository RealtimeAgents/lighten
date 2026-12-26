//! The right to act, between those who need it and the shell, which gives it.
//!
//! Nobody asks for it and nobody gives it back. Whoever needs it says so by its own state: the task
//! runs, an instant command waits, a call of Live's has actions to send. One function looks at them
//! all, in one order, and at what speaks against it now ([`Session::wants_the_right`]); one compares
//! what comes of that with what the shell has said, and sends the difference
//! ([`Session::mind_the_right`]); what the shell says comes in at one place
//! ([`Session::right_changed`], [`Session::right_refused`]).
//!
//! What the gate still has of whoever had the right goes with it. So after work that was broken off
//! it goes back even where somebody else needs it next ([`Session::right_break`]).
//!
//! Not here: which agent acts for the task (`written.rs`, [`Session::move_right`]), and the epochs, the
//! user's hand and what they void, which are the gate's.

use std::time::Duration;

use ra_protocol::{
    CoreMessage, Holder, HolderReason, HolderRequest, Party, Refused, RefusedReason,
};
use ra_words::say;
use tokio::time::Instant;

use crate::StoppedBy;
use crate::progress::Step;
use crate::session::task::breaks::Break;
use crate::session::task::operations::By;
use crate::session::{Session, TaskState, Timer};

/// After this many refusals in a row the user is told what the session waits for.
const REFUSALS_BEFORE_SAYING: u32 = 4;

pub(in crate::session) struct Right {
    /// Who has it, as the shell last said.
    holder: Party,
    /// The request the shell has not answered.
    asked: Option<Asked>,
    requests: u64,
    /// After a refusal: when to ask again, and how many there were in a row.
    again_at: Option<Instant>,
    refused: u32,
    /// The agent it was last wanted for in the task under way.
    worker: Option<usize>,
    /// What it was wanted for is broken off.
    over: bool,
}

struct Asked {
    id: u64,
    /// `None`: it goes back.
    need: Option<Need>,
}

/// What somebody wants it for.
#[derive(Clone)]
enum Need {
    /// The work of this agent in the task under way.
    Agent(usize),
    Instant,
    /// The call of Live's in conversation that has this reply.
    Call(String),
    /// Live's own policy.
    Policy,
}

enum Wish {
    For(Need),
    /// Nobody asks for it, and whoever has it keeps it.
    Stays,
    Back,
}

impl Default for Right {
    fn default() -> Self {
        Self {
            holder: Party::Nobody {},
            asked: None,
            requests: 0,
            again_at: None,
            refused: 0,
            worker: None,
            over: false,
        }
    }
}

impl Right {
    /// Who has it, as the shell last said: also the user, or a client outside the shell.
    pub(in crate::session) fn holder(&self) -> &Party {
        &self.holder
    }

    /// Whether an agent has it, the session's own or a client outside the shell.
    pub(in crate::session) fn is_an_agent_s(&self) -> bool {
        matches!(self.holder, Party::Agent { .. })
    }
}

impl Session {
    pub(in crate::session) fn has_right(&self, i: usize) -> bool {
        matches!(&self.right.holder, Party::Agent { name } if *name == self.agents[i].config.name)
    }

    /// Whether one of the session's agents has it. An agent of another, such as an MCP client acting
    /// through the shell, may have it too: its right is not this core's to give back.
    pub(in crate::session) fn right_is_ours(&self) -> bool {
        (0..self.agents.len()).any(|i| self.has_right(i))
    }

    /// Whether none of the session's agents has it or is about to: the mouse and the keyboard are the
    /// user's.
    pub(in crate::session) fn right_is_unused(&self) -> bool {
        !self.right_is_ours() && self.right.asked.is_none()
    }

    // ---- the decision ----

    /// Who needs it, the first of them first, and what speaks against giving it to them now.
    fn wants_the_right(&self) -> Wish {
        if self.budget.spent() {
            return Wish::Back;
        }
        // Another agent has the task from here on, whatever the one before it waited for.
        if self.right_moves() {
            return Wish::For(Need::Agent(self.actor));
        }
        let actor_has = self.has_right(self.actor);
        let live_has = self.live_mode.agent.is_some_and(|i| self.has_right(i));
        // At work Live is the agent that acts.
        let talks = !self.live_acts();
        // Whoever has it keeps it until its action is done, which would go with it. This never holds
        // against the user: after their hand, a stop, a pause or a limit it does not come this far
        // (`right_break`).
        if actor_has && self.instants_act() || live_has && talks && self.live_is_at_it() {
            return Wish::Stays;
        }

        let state = self.task.as_ref().map(|task| task.state);
        let let_go = self.has_let_go();
        let need = match state {
            Some(TaskState::Running) if !let_go => Some(Need::Agent(self.actor)),
            _ => self.instants.waiting().then_some(Need::Instant),
        };
        let held_off = need.is_some();
        if let Some(need) = need.filter(|_| actor_has || self.may_be_given_now()) {
            return Wish::For(need);
        }
        if talks && let Some(call) = self.live_mode.call_waits() {
            return Wish::For(Need::Call(call.into()));
        }
        if self.own_policy().is_some() {
            return Wish::For(Need::Policy);
        }

        // Nobody asks for it now. A task that asked the user in words keeps it for their answer.
        let stays = match live_has {
            true => talks && self.live_mode.has_calls(),
            false => held_off || matches!(state, Some(TaskState::WaitingUser)),
        };
        // An action that waits for the user's word would go back with it.
        match stays || self.asked_about().is_some() || let_go && self.instants.busy() {
            true => Wish::Stays,
            false => Wish::Back,
        }
    }

    /// Whether the gate has this action and has not said what became of it: it goes with the right.
    pub(in crate::session) fn is_on_its_way(&self, id: &str) -> bool {
        let track = self.world.actions.get(id);
        track.is_some_and(|track| track.fin.is_none())
    }

    /// Whether the task under way goes on with another agent than the one it was last wanted for.
    fn right_moves(&self) -> bool {
        let before = self.right.worker.filter(|_| self.live() && !self.paused());
        before.is_some_and(|before| before != self.actor)
    }

    /// Whether nothing speaks against giving it to the agent that acts.
    fn may_be_given_now(&self) -> bool {
        // It goes to nobody else while an action waits for the user's word.
        !(self.asked_about().is_some() && self.right_is_ours())
            && !self.is_reached_for()
            && self.right.again_at.is_none_or(|at| Instant::now() >= at)
    }

    /// Asks the shell for it, or gives it back, where that is not what the shell last said or was last
    /// asked. After every input, twice: before the user or a model is asked anything, who may have to
    /// wait for it, and once all is done, for what came of that.
    pub(in crate::session) fn mind_the_right(&mut self) {
        let over = std::mem::take(&mut self.right.over);
        let wish = match over {
            true => Wish::Back,
            false => self.wants_the_right(),
        };
        // It was asked for the work of a task that waits by itself now.
        let over = over || matches!(wish, Wish::Back) && self.watching();
        let moves = matches!(wish, Wish::For(Need::Agent(_))) && self.right_moves();
        if let Wish::For(Need::Agent(i)) = wish {
            self.right.worker = Some(i);
        }
        let asked = self.right.asked.as_ref();
        // Else one request at a time.
        if asked.is_some() && !over && !moves {
            return;
        }
        let need = match wish {
            Wish::For(need) if asked.is_none() && self.has_right(self.needed_by(&need)) => return,
            Wish::For(need) => Some(need),
            Wish::Back if asked.map_or(self.right_is_ours(), |asked| asked.need.is_some()) => None,
            Wish::Back | Wish::Stays => return,
        };
        let agent = need.as_ref().map(|need| self.needed_by(need));
        let right = &mut self.right;
        right.requests += 1;
        right.again_at = None;
        let request_id = right.requests;
        right.asked = Some(Asked {
            id: request_id,
            need,
        });
        self.send(CoreMessage::HolderRequest(HolderRequest {
            request_id,
            agent: agent.map(|i| self.agents[i].config.name.clone()),
        }));
    }

    fn needed_by(&self, need: &Need) -> usize {
        match need {
            Need::Agent(i) => *i,
            Need::Instant => self.actor,
            Need::Call(_) | Need::Policy => self.live_mode.agent.expect("it has them"),
        }
    }

    // ---- when work is broken off ----

    pub(in crate::session) fn right_break(&mut self, by: Break<'_>) {
        let right = &mut self.right;
        match by {
            Break::Begins => (right.again_at, right.refused, right.worker) = (None, 0, None),
            Break::Pause => (right.again_at, right.over) = (None, true),
            // A word or a client stops what is under way whatever that is. After the user's hand or the
            // stop key the gate has taken it already.
            Break::Stop { silent, gate } => {
                right.again_at = None;
                right.over |= silent && gate.is_none();
            }
            Break::Halt => right.again_at = None,
            Break::Told => right.over = true,
            // The user still has the mouse, whatever they said.
            Break::Words | Break::Heard { .. } => {}
            Break::Ends | Break::Ended | Break::Left => {}
        }
    }

    // ---- what the shell says ----

    /// It was given or given back, or the user took it.
    pub(in crate::session) fn right_changed(&mut self, holder: Holder) {
        self.world.epoch = holder.epoch;
        self.world.held.retain(|key| !holder.released.contains(key));
        let silent = matches!(holder.reason, HolderReason::Stop | HolderReason::Escape);
        let had_let_go = match holder.reason {
            HolderReason::Stop
            | HolderReason::Escape
            | HolderReason::UserInput
            | HolderReason::PermissionLost
            | HolderReason::DisplaysChanged => {
                let gate = Some(&holder);
                self.break_off(Break::Stop { silent, gate }).had_let_go
            }
            HolderReason::Startup | HolderReason::Requested | HolderReason::UserSaid => {
                self.gate_dropped(&holder);
                false
            }
        };
        let answers = |asked: &mut Asked| holder.request_id == Some(asked.id);
        self.right.asked.take_if(answers);
        // Before the task is stopped: with its end goes back what one of the agents still has.
        self.right.holder = holder.holder;
        if !self.right.is_an_agent_s() {
            self.works_left();
        }
        match &self.right.holder {
            Party::Agent { name } => {
                let name = name.clone();
                self.right.refused = 0;
                if !self.right_is_ours() {
                    self.operates(By::Client(&name), &name);
                }
            }
            Party::User {} => self.takes_over(had_let_go),
            Party::Nobody {} => match holder.reason {
                HolderReason::Stop | HolderReason::Escape => self.stop_task(self.stopped_by()),
                HolderReason::UserInput => self.takes_over(had_let_go),
                HolderReason::PermissionLost => self.stop_task(StoppedBy::Permission),
                HolderReason::DisplaysChanged => self.stop_task(StoppedBy::Displays),
                HolderReason::Startup | HolderReason::Requested | HolderReason::UserSaid => {}
            },
        }
    }

    /// It was not given.
    pub(in crate::session) fn right_refused(&mut self, refused: Refused, now: Instant) {
        let answers = |asked: &mut Asked| asked.id == refused.request_id;
        let asked = self.right.asked.take_if(answers);
        match asked.and_then(|asked| asked.need) {
            // An answer to an earlier one, or it was going back.
            None => return,
            // Live says so itself: the user it talks with asks again.
            Some(Need::Call(call)) => return self.live_refused(Some(&call), refused.reason),
            Some(Need::Policy) => return self.live_refused(None, refused.reason),
            Some(Need::Agent(_) | Need::Instant) => {}
        }
        match refused.reason {
            RefusedReason::UserActive => {
                if self.live() {
                    self.step_now(Step::ControlRefused {});
                }
                self.right.refused += 1;
                if self.right.refused == REFUSALS_BEFORE_SAYING {
                    self.notice(say!("notice.hand_busy"));
                }
                let delay = Duration::from_millis(self.config.holder_retry_ms);
                self.right.again_at = Some(now + delay);
                self.after(delay, Timer::Tick);
            }
            RefusedReason::Stopped => {
                self.stop_task(self.stopped_by());
                self.instants_stopped();
            }
        }
    }
}
