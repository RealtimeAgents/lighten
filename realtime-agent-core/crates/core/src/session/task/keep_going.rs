//! What keeps a persistent task ([`crate::Config::persistent`]) going where an ordinary one
//! ends. Its model writes the goal as a list, which the core keeps ([`crate::goals`]) and puts
//! into every request; `done` ends the task only with nothing left on it, and written on a picture
//! that shows what the last action did. After a request without an answer, a reply
//! nothing came of, or a `fail` the task goes on: when the model is asked again, and which one,
//! [`crate::retry`] says.

use std::time::Duration;

use ra_commands::goals;
use ra_protocol::{Action, Reason, ReceiptStatus};
use ra_words::{Wording, say};
use serde_json::json;
use tokio::time::Instant;

use super::of_task::When;
use crate::TaskPhase;
use crate::config::{AgentConfig, Config};
use crate::goals::{cut, short};
use crate::progress::RightMoved;
use crate::retry::{Others, Retry, Trouble, Who};
use crate::session::request::tell::{Note, Whom};
use crate::session::screen::looks::Look;
use crate::session::{
    Cmd, Flow, Run, Session, Task, TaskState, Timer, ToUser, Track, WORDS_SHOWN, What,
};

/// The instructions of the list, before its lines ([`goals::GRAMMAR`]).
pub(in crate::session) const LIST: &str = "
You are told the goal once and then left to work until it is reached, which may take many minutes.
In your first reply write the goal as a list: a line for each thing to do, and one for each thing to
wait for with what to do when it comes. Every request brings the list back to you, and your older
replies only for a while. Bring it up to date as soon as the screenshot shows that something came or
is done.
";

/// When agent `agent` is asked again after some trouble, and which model, from a task's start.
pub(in crate::session) fn retry(config: &Config, agent: &AgentConfig) -> Retry {
    let others = Others {
        backup: agent.hedge.is_some(),
        // Whoever gives it work says so.
        stronger: false,
    };
    Retry::new(config.retry, others)
}

impl Task {
    /// How long it has run, the waits for the user not counted: the clock of its list.
    pub(in crate::session) fn ran(&self) -> Duration {
        let now = Instant::now();
        let waiting = self.waiting_since.map_or(Duration::ZERO, |at| now - at);
        (now - self.began).saturating_sub(self.waited + waiting)
    }

    /// How its list stands, for the words it ends with: after a `done` only what was dropped is
    /// news.
    pub(in crate::session) fn standing(&self, phase: TaskPhase) -> Wording {
        let mut standing = self.goals.standing();
        if phase == TaskPhase::Done {
            standing.done.clear();
        }
        standing.in_words()
    }
}

impl Run {
    /// Whether the picture it was asked for shows what the action did: it was taken once the
    /// screen was at rest after it.
    fn saw(&self, track: &Track) -> bool {
        let rest = track.settled.as_ref().and_then(|settled| settled.frame_id);
        !track.open() && rest.is_none_or(|rest| self.proposed_on >= rest)
    }
}

impl Session {
    /// Whether the task has a list: a persistent one does, and one that was persistent when it
    /// was written keeps it.
    pub(in crate::session) fn has_list(&self) -> bool {
        self.rules().kept_to_its_list
            || (self.task.as_ref()).is_some_and(|task| !task.goals.is_empty())
    }

    /// The list as every request carries it, with what the screen is watched for when `waits`; for
    /// the acting agent of a persistent task also that it is still to be written.
    pub(in crate::session) fn list_text(&self, acting: bool, fresh: bool, waits: bool) -> String {
        let task = self.task.as_ref().filter(|_| !fresh);
        let mut text = task.map_or(String::new(), |task| {
            let watched = match waits {
                true => task.awaits.items(),
                false => Vec::new(),
            };
            task.goals.text(task.ran(), &watched)
        });
        let stale = Duration::from_secs_f64(self.config.persistent_stale_s);
        let still = task.and_then(|task| {
            let moved = task.goals.moved_at().filter(|_| task.goals.to_do())?;
            Some(task.ran() - moved).filter(|still| *still >= stale)
        });
        if let Some(still) = still {
            text.push_str(&format!(
                "Nothing on it has changed for {}.\n",
                short(still)
            ));
        }
        if text.is_empty() && acting && self.rules().kept_to_its_list {
            text.push_str("The task's list is empty: write it first.\n");
        }
        if let Some(task) = task.filter(|_| acting && waits) {
            text.push_str(&task.awaits.text());
        }
        if let Some(asked) = task
            .map(|task| task.questions.join(" "))
            .filter(|q| !q.is_empty())
        {
            text.push_str(&format!(
                "You asked the user, and no answer has come yet: {asked}\n"
            ));
        }
        text
    }

    /// Carries out `line`, one of the list's.
    pub(in crate::session) fn item(&mut self, i: usize, run: &mut Run, line: &str) -> Flow {
        let edit = goals::parse(line).map_err(|error| error.0);
        let goals = self.task.as_ref().map(|task| &task.goals);
        if run.acting
            && i == self.actor
            && let (Ok(edit), Some(goals)) = (&edit, goals)
            && let Some(number) = goals.listed(edit)
        {
            return self.done(run, line, What::Listed(number), Flow::Continue);
        }
        let shown = matches!(
            edit,
            Ok(goals::Edit::Done { .. } | goals::Edit::Again { .. })
        );
        let waits_no_more = match &edit {
            Ok(
                goals::Edit::Came { item, .. }
                | goals::Edit::Done { item, .. }
                | goals::Edit::Drop { item, .. },
            ) => Some(*item),
            _ => None,
        };
        let changed = if !run.acting || i != self.actor {
            Err("only the agent that holds the right to act keeps the list".into())
        } else if shown && run.acts > 0 {
            Err(
                "you have not seen what this reply's actions did: mark the item once a \
                 screenshot shows it"
                    .into(),
            )
        } else {
            let task = self.task.as_mut().expect("a reply is read for a task");
            let at = task.ran();
            edit.and_then(|edit| task.goals.change(edit, at))
        };
        let what = match changed {
            Ok(()) => {
                run.listed = true;
                // Work moved the list, and not words alone: what went wrong before is behind it.
                let task = self.task.as_mut().expect("seen above");
                if task.actions > task.listed_actions {
                    task.listed_actions = task.actions;
                    self.agents[i].mind.moved();
                }
                self.record(json!({
                    "kind": "task",
                    "event": "item",
                    "task": run.call.task,
                    "reply_id": run.call.reply_id,
                    "line": line,
                }));
                if let Some(number) = waits_no_more {
                    self.item_waits_no_more(number);
                }
                What::Fine
            }
            Err(why) => What::Bad(why),
        };
        self.done(run, line, what, Flow::Continue)
    }

    // ---- done and fail ----

    /// Why a `done` does not end the task under way, if it does not: a persistent one ends only with
    /// nothing left on its list, and when its agent had seen what the last action did as it wrote
    /// that, in reply `run`. Without one it is not the agent that says so.
    fn lacks(&self, run: Option<&Run>) -> Option<String> {
        if !self.rules().kept_to_its_list {
            return None;
        }
        let goals = &self.task.as_ref()?.goals;
        let left = goals.left();
        let unseen = |run: &Run| self.world.actions.values().any(|track| !run.saw(track));
        if !left.is_empty() {
            Some(format!("the list still holds: {left}"))
        } else if goals.standing().done.is_empty() {
            Some("nothing on the task's list is done".into())
        } else if run.is_some_and(unseen) {
            Some("no screenshot had shown what your last action did when you wrote it".into())
        } else {
            None
        }
    }

    /// Whether the `done` of the acting agent `i` does not end its task: then it is told why, and the
    /// task goes on. Without a `run` it is the outermost member that is done (`written.rs`).
    pub(in crate::session) fn refuses_done(&mut self, i: usize, run: Option<&Run>) -> bool {
        let Some(why) = self.lacks(run) else {
            return false;
        };
        let who = run.map_or(Who::Main, Run::who);
        let note = format!("`done` does not end this task yet: {why}.");
        self.not_ended(i, who, note, "");
        if self.may_be_done() {
            // What the last action did, a frame that is still to come shows.
            self.looks_anew();
        }
        true
    }

    /// No agent is asked again over a picture that came before this.
    pub(in crate::session) fn looks_anew(&mut self) {
        let task = self.task.as_mut().expect("it goes on");
        task.look_after = Some(Instant::now());
    }

    /// Whether a model that finds the task finished may end it.
    pub(in crate::session) fn may_be_done(&self) -> bool {
        self.lacks(None).is_none()
    }

    /// The `done` or `fail` of the acting agent `i` does not end the task, and `note` tells it why.
    /// One that keeps writing it is asked ever later, as one that writes no command, and then the
    /// user is told `what` is in the way, if that is known.
    pub(in crate::session) fn not_ended(&mut self, i: usize, who: Who, note: String, what: &str) {
        if self.outermost_ended() {
            return self.runs_again(note);
        }
        let again = self.rules().tries_again;
        let note = Note {
            at_once: !again,
            ..note.into()
        };
        self.tell(Whom::Agent(i), note);
        if !again {
            return;
        }
        let what = what.lines().collect::<Vec<_>>().join(" ");
        self.again(i, Trouble::Nothing, who, &cut(&what, WORDS_SHOWN).into());
    }

    // ---- what came of a reply ----

    /// The action was carried out: the task is at work.
    pub(in crate::session) fn carried_out(&mut self, action_id: &str) {
        let track = &self.world.actions[action_id];
        let of = track.task;
        if let Some(task) = self.task.as_mut().filter(|task| task.id == of)
            && !matches!(track.action, Action::Wait { .. })
        {
            task.idle_since = Instant::now();
        }
    }

    /// The acting agent `i` is to be asked again, and what became of its last reply is known: that
    /// is counted, once. Nothing came of one whose actions were all refused, or that looked for what
    /// is not there; an ordinary task goes on from any that acted or looked.
    pub(in crate::session) fn weigh(&mut self, i: usize) {
        let mind = &mut self.agents[i].mind;
        let Some(last) = mind.last.as_mut().filter(|last| !last.weighed) else {
            return;
        };
        last.weighed = true;
        let looked = |cmd: &Cmd| match cmd.what {
            What::Look(look @ Look::Control(_)) => Some(look),
            _ => None,
        };
        let looks: Vec<Look> = last.cmds.iter().filter_map(looked).collect();
        let mut refused = String::new();
        let mut came: Vec<bool> = looks
            .into_iter()
            .map(|look| self.look_showed(look))
            .collect();
        let mind = &mut self.agents[i].mind;
        let last = mind.last.as_ref().expect("seen above");
        for cmd in &last.cmds {
            use ReceiptStatus::{Applied, Dropped, Interrupted};
            match &cmd.what {
                What::Action(id) => {
                    let track = self.world.actions.get(id);
                    // One that was taken back says nothing.
                    let fin = track.and_then(|track| track.fin.as_ref());
                    let Some(fin) = fin.filter(|fin| fin.status != Dropped) else {
                        continue;
                    };
                    came.push(matches!(fin.status, Applied | Interrupted));
                    if fin.reason == Some(Reason::InjectionFailed) {
                        let why = fin.detail.as_deref().unwrap_or("no reason given");
                        refused = format!("the system refuses the input: {why}");
                    }
                }
                _ => {}
            }
        }
        let who = last.who;
        if came.contains(&true) {
            mind.moved();
        } else if !came.is_empty() && self.rules().tries_again && !self.thinks(i) {
            self.again(i, Trouble::Nothing, who, &refused.into());
        }
    }

    // ---- a question to the user ----

    /// The acting agent asks the user something. The task goes on beside the question, which every
    /// request brings back until the user says something.
    pub(in crate::session) fn asks_beside(&mut self, ask: ToUser) {
        let i = ask.agent;
        let task = self.task.as_mut().expect("a reply is read for a task");
        if task.questions.contains(&ask.text) {
            let note = "You asked the user that before; it is on their screen, and no answer has \
                        come yet.";
            self.tell(Whom::Agent(i), note);
        } else {
            task.asks_in_words(ask.text.clone());
            self.show_question(&ask);
        }
        // Asking alone moves nothing: one that does nothing else is asked ever later.
        if ask.acts == 0
            && self
                .again(i, Trouble::Nothing, ask.who, &Wording::default())
                .is_zero()
        {
            // With the next frame and not before: an answer given at once goes with it.
            self.agents[i].mind.next = When::Rest;
        }
    }

    /// A question nobody answers ends the task as an unanswered pause does, once nothing else
    /// was done for as long and nothing is waited for. A policy that acts may wait for its moment,
    /// and a member's code may do what takes long.
    pub(in crate::session) fn mind_the_questions(&mut self) {
        let wait = Duration::from_secs_f64(self.config.persistent_pause_s);
        let Some(task) = self.task.as_ref().filter(|task| {
            self.rules().goes_on_alone
                && matches!(task.state, TaskState::Running | TaskState::Watching { .. })
                && !task.questions.is_empty()
                && !task.goals.waits()
                && !self.policy_acts()
                && !self.members.code_works()
                && Instant::now() >= task.idle_since + wait
                // What is under way may yet be carried out.
                && self.world.actions.values().all(|track| track.fin.is_some())
        }) else {
            return;
        };
        let text = say!("end.no_answer", asked = task.questions.join(" "));
        self.end_task(TaskPhase::Failed, text);
    }

    // ---- asked again ----

    /// Nothing came of a request to `who` of the acting agent `i`; `what` says why, for one that
    /// got no answer or an agent that sees no way on. The task goes on: the agent is asked again
    /// when its rule says, which is after the time returned, and the rule names the model. The user
    /// is told once, not at each try. While nobody can be asked for long, another agent may do the
    /// work.
    pub(in crate::session) fn again(
        &mut self,
        i: usize,
        trouble: Trouble,
        who: Who,
        what: &Wording,
    ) -> Duration {
        let now = Instant::now();
        let task = self.task.as_ref().expect("a request is made for a task");
        let (id, ran) = (task.id, task.ran());
        let agent = &mut self.agents[i];
        let again = agent.mind.retry.after(trouble, who, ran);
        agent.mind.next = When::Later {
            at: now + again.wait,
            changed: (trouble == Trouble::Nothing).then_some(now),
        };
        let long = !self.nobody_for(i).is_zero();
        self.after(again.wait, Timer::Tick);
        self.record(json!({
            "kind": "task",
            "event": "again",
            "task": id,
            "agent": self.agents[i].config.name,
            "why": trouble,
            "who": again.who,
            "after_ms": again.wait.as_millis() as u64,
        }));
        let (why, detail, told) = match trouble {
            Trouble::NoAnswer | Trouble::Unreachable => (
                RightMoved::NoChange,
                say!("stuck.no_answer", why = what),
                match long {
                    true => say!("notice.no_answer_for_long", why = what),
                    false => say!("notice.no_answer", why = what),
                },
            ),
            Trouble::Nothing if what.is_empty() => (
                RightMoved::NoChange,
                say!("stuck.nothing_came"),
                Wording::default(),
            ),
            Trouble::Nothing => (
                RightMoved::Failed,
                say!("stuck.gave_up", why = what),
                say!("notice.sees_no_way", why = what),
            ),
        };
        if again.stands_in {
            self.stands_in(i, what);
        } else if again.tell && !told.is_empty() {
            self.notice(told);
        }
        let stuck = again.who == Who::Stronger || long;
        if stuck || again.tell {
            self.stalls(i, why, &detail, stuck);
        }
        again.wait
    }

    /// What went wrong before is behind the task: its agents are asked at once.
    pub(in crate::session) fn troubles_over(&mut self) {
        let ran = self.task_ran();
        for agent in &mut self.agents {
            agent.mind.waits_no_more();
            agent.mind.retry.news(ran);
        }
    }

    /// Whether agent `i`'s request goes to its backup model, its own being away.
    pub(in crate::session) fn asks_backup(&self, i: usize) -> bool {
        i == self.actor && self.agents[i].mind.retry.who(self.task_ran()) == Who::Backup
    }

    /// How long the task has run.
    pub(in crate::session) fn task_ran(&self) -> Duration {
        self.task.as_ref().map_or(Duration::ZERO, Task::ran)
    }

    /// Agent `i` looks at the screen anew, told why with `note`.
    pub(in crate::session) fn ask_anew(&mut self, i: usize, note: String) {
        self.tell(Whom::Agent(i), Note::at_once(note));
    }
}
