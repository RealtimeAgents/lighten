//! The course of a task: words that begin one or change the one under way ([`Session::on_user_text`]), its
//! start and its end, and who stopped it.

use std::time::Duration;

use ra_protocol::{Epoch, Holder, HolderReason, Reason, ReceiptStatus};
use ra_words::{Wording, say};
use serde_json::json;
use tokio::time::Instant;

use crate::config::Wake;
use crate::progress::Step;
use crate::session::action::track::Final;
use crate::session::request::tell::{Note, Whom};
use crate::session::task::breaks::Break;
use crate::session::task::budget::budget_used_up;
use crate::session::task::of_task::{Mind, Task, TaskState};
use crate::session::{Session, Timer};
use crate::{StoppedBy, Taken, TaskPhase, TaskReport, progress};

/// How many ended tasks a client outside the shell can still ask about.
pub(in crate::session) const PAST_TASKS: usize = 16;

impl Session {
    /// The user's text, from the shell or from a client outside it. `voided` is the epoch the
    /// shell voids for these words: it does when an agent holds the right, and a client's text
    /// voids none.
    pub(in crate::session) fn on_user_text(
        &mut self,
        text: String,
        voided: Option<Epoch>,
    ) -> Taken {
        self.words = None;
        if let Some(budget) = self.config.budget_usd.filter(|_| self.over_budget()) {
            let why = budget_used_up(budget);
            self.notice(why.clone());
            return Taken::Refused(why.into());
        }
        if !self.takes_tasks() && !crate::instant::stops(&text, &self.config.instant) {
            let why = say!("notice.no_agent");
            self.notice(why.clone());
            return Taken::Refused(why.into());
        }
        self.looks_where_the_user_is();
        self.began_elsewhere();
        // Judged before the text changes the task and the agent the guess was made on.
        let guess = self.speculation.take().map(|mut guess| {
            let fit = self.fits(&guess, &text);
            // Its reply, ready at once, would act under the void one.
            guess.run.after_epoch = voided;
            (guess, fit)
        });
        if self.instant(&text, voided) {
            if let Some((guess, _)) = guess {
                self.drop_speculation(guess, Some(&text), "the text is an instant command");
            }
            return Taken::Instant;
        }
        if self.paused() {
            if let Some((guess, _)) = guess {
                self.drop_speculation(guess, Some(&text), "the task is paused");
            }
            let id = self.task.as_ref().expect("it is paused").id;
            if self.user_talks && self.talks_to != self.pause_now() {
                self.said_before_the_pause(text);
            } else {
                self.said_to_paused(text, None);
            }
            return Taken::UnderWay(id);
        }
        self.began_heard();
        self.works_said(&text);
        let state = self.task.as_ref().map(|task| task.state);
        let taken = match state {
            None | Some(TaskState::Ended) => {
                // The words count for a piece of work, and the task that begins with them for the next:
                // the records number them so.
                self.new_work();
                self.start_task(text.clone())
            }
            Some(state) => {
                // Before the policy that was asked for is taken back: this may be the user's yes.
                self.policy_hears();
                self.reach_over();
                Taken::UnderWay(self.steered(state, &text))
            }
        };
        if let Some((guess, fit)) = guess {
            let running = self
                .task
                .as_ref()
                .is_some_and(|task| task.state == TaskState::Running);
            match fit {
                Ok(()) if running && !self.has_a_round_left() => {
                    let why = "the task has had as many rounds as it may";
                    self.drop_speculation(guess, Some(&text), why);
                }
                Ok(()) if running && self.members.on() => self.guess_waits(guess, text),
                Ok(()) if running => self.adopt(guess, &text),
                Ok(()) => self.drop_speculation(guess, Some(&text), "no task took the text"),
                Err(why) => self.drop_speculation(guess, Some(&text), why),
            }
        }
        taken
    }

    /// The task under way, which is in `state`, is told `text` and thinks anew. Returns its id.
    pub(in crate::session) fn steered(&mut self, state: TaskState, text: &str) -> u64 {
        self.break_off(Break::Words);
        self.record(json!({"kind": "task", "event": "user", "text": text}));
        self.goes_on();
        self.troubles_over();
        let id = self.task_hears(text);
        self.step(id, Step::User { text: text.into() });
        if matches!(state, TaskState::Watching { .. }) {
            self.reset_after_wait();
        }
        self.break_off(Break::Heard {
            works: state == TaskState::Running,
        });
        id
    }

    /// Words for the task under way, whose id it returns.
    pub(in crate::session) fn task_hears(&mut self, text: &str) -> u64 {
        let task = self.task.as_mut().expect("the caller has one");
        let asked = std::mem::take(&mut task.questions);
        task.user.push(match asked.is_empty() {
            true => text.to_string(),
            false => format!("{text} (you had asked: {})", asked.join(" ")),
        });
        let id = task.id;
        self.members_hear(text);
        self.words_end_watches();
        id
    }

    /// The task goes on after a wait for the user, which is no time it ran.
    pub(in crate::session) fn goes_on(&mut self) {
        let task = self.task.as_mut().expect("the caller has one");
        task.state = TaskState::Running;
        let Some(since) = task.waiting_since.take() else {
            return;
        };
        let stood = Instant::now() - since;
        task.waited += stood;
        task.awaits.stood_still(stood);
        self.looks_at_the_time();
    }

    pub(in crate::session) fn start_task(&mut self, text: String) -> Taken {
        if let Some(budget) = self.config.budget_usd
            && self.config.spent.so_far() >= budget
        {
            let why = budget_used_up(budget);
            self.notice(why.clone());
            return Taken::Refused(why.into());
        }
        self.looks_where_the_user_is();
        self.break_off(Break::Begins);
        self.earlier
            .keep(self.config.earlier_tasks, self.clock.now());
        self.memory_anew(&text);
        self.record_actions_left();
        self.records.none_open();
        self.memory_sources();
        self.operation_forgotten();
        self.world.actions.clear();
        self.world.changes.not_acted();
        self.agents_looks_done();
        self.next_task += 1;
        let id = self.next_task;
        self.actor = self.first_actor;
        for i in 0..self.agents.len() {
            let agent = &mut self.agents[i];
            agent.mind = Mind::new(&self.config, &agent.config);
            if i == self.actor {
                agent.mind.wakes();
            }
            for wake in agent.config.wake.clone() {
                if let Wake::Every(seconds) = wake {
                    self.after(
                        Duration::from_secs_f64(seconds),
                        Timer::Every {
                            agent: i,
                            task: id,
                            seconds,
                        },
                    );
                }
            }
        }
        let told = self.displays_told();
        if let Some(told) = told {
            self.tell(Whom::Acts, told);
        }
        let began = Instant::now();
        self.works_anew(&text);
        // Before the start's record: the books of the task before it come first.
        self.books_begin(id, began);
        let from = self.whose.task_begins(id);
        self.record(
            json!({"kind": "task", "event": "start", "task": id, "text": text, "from": from}),
        );
        let before = self.task.replace(Task::new(id, text.clone(), began));
        self.looks_at_the_time();
        self.older_anew();
        self.apps_anew();
        self.live_talk_over();
        let what = progress::What::Goal;
        self.step(id, Step::Start { what, text });
        self.watchers_wake();
        self.members_begin(None);
        if let Some(before) = before {
            self.past.push_back(report(&before));
            if self.past.len() > PAST_TASKS {
                self.past.pop_front();
            }
        }
        Taken::Started(id)
    }

    /// Ends the task under way as `phase`: done, failed or stopped, with `text` for the user.
    pub(in crate::session) fn end_task(&mut self, phase: TaskPhase, text: impl Into<Wording>) {
        let text = text.into();
        if !self.live() {
            return;
        }
        self.break_off(Break::Ends);
        let did = self.did_last();
        let task = self.task.as_mut().expect("it is under way");
        task.state = TaskState::Ended;
        // How it ended a team says itself, and nobody else does.
        let says = phase == TaskPhase::Done && self.agents[self.actor].config.thinks();
        let standing = match says {
            true => Wording::default(),
            false => task.standing(phase),
        };
        let text = match (text.is_empty(), standing.is_empty()) {
            (_, true) => text,
            (true, false) => standing.clone(),
            (false, false) => say!("text.lines", first = text, next = standing.clone()),
        };
        self.break_off(Break::Ended);
        let ok = phase == TaskPhase::Done;
        let task = self.task.as_mut().expect("seen above");
        let now = Instant::now();
        task.ended = Some((phase, text.to_string(), now));
        let stopped = match phase {
            TaskPhase::Stopped(by) => Some(by),
            _ => None,
        };
        let end = Step::End {
            text: text.clone(),
            ms: (now - task.began).as_millis() as u64,
            actions: task.actions,
            stopped,
        };
        // For a model: a stop's text speaks to the user ("You took over.").
        let outcome = match (stopped, ok, text.is_empty()) {
            (Some(by), ..) if standing.is_empty() => format!("stopped: {}", by.in_words()),
            (Some(by), ..) => format!("stopped: {}. {standing}", by.in_words()),
            (None, true, true) => "done".to_string(),
            (None, true, false) => format!("done: {text}"),
            (None, false, true) => "not finished".to_string(),
            (None, false, false) => format!("not finished: {text}"),
        };
        self.earlier.ended(
            task.id,
            &task.text,
            &task.user,
            did,
            outcome.clone(),
            self.clock.now(),
        );
        let task_id = task.id;
        self.books_end(now);
        let mut record =
            json!({"kind": "task", "event": "end", "task": task_id, "ok": ok, "text": text});
        if let Some(by) = stopped {
            record["stopped"] = json!(by);
        }
        // What the app itself says in it, by its key: History has it in the user's language.
        let words = text.by_key();
        if words.is_object() {
            record["words"] = words;
        }
        self.record(record);
        self.whose.ends(task_id);
        self.step(task_id, end);
        // The end in words, for a shell that shows only lines of text. One that shows the steps
        // has it in the end step just sent: the id tells it so, and it need not show it twice.
        self.own_words(
            "core-end",
            match (ok, text.is_empty()) {
                (_, false) => text,
                (true, true) => say!("end.done"),
                (false, true) => say!("end.not_finished"),
            },
        );
        self.break_off(Break::Told);
        for i in 0..self.agents.len() {
            if !self.agents[i].config.may_act && self.agents[i].config.wake.contains(&Wake::TaskEnd)
            {
                let note = Note::at_once(format!("The task has ended, {outcome}."));
                self.tell(Whom::Agent(i), note);
            }
        }
        self.memory_task_ended(phase);
    }

    /// The actions the gate dropped as the right to act changed hands are over.
    pub(in crate::session) fn gate_dropped(&mut self, holder: &Holder) {
        let reason = match holder.reason {
            HolderReason::UserInput => Reason::UserTakeover,
            HolderReason::Stop | HolderReason::Escape => Reason::Stopped,
            HolderReason::UserSaid => Reason::UserSaid,
            _ => Reason::NotHolder,
        };
        let status = ReceiptStatus::Dropped;
        for id in &holder.dropped {
            let of = self.world.actions.get(id).map(|track| track.task);
            let by_end = of.is_some_and(|task| self.by_the_end(task, status));
            if let Some(track) = self.world.actions.get_mut(id)
                && track.fin.is_none()
            {
                track.fin = Some(Final {
                    status,
                    reason: Some(reason),
                    detail: None,
                    progress: None,
                    by_end,
                });
                track.resolved = Some(Instant::now());
                let (task, steps) = (track.task, track.steps);
                self.tell_late(id);
                if steps {
                    let dropped = Step::Result {
                        action_id: id.clone(),
                        status,
                        reason: Some(reason),
                        detail: None,
                        way: None,
                        by_end,
                    };
                    self.step(task, dropped);
                }
            }
        }
    }

    /// Whether an action of `task` that comes out so now was taken back by the end of it, and did not fail.
    /// The one place that says it: the card, History and the records go by it. The reason does not: a
    /// budget that is used up stops the gate as the user's key does.
    pub(in crate::session) fn by_the_end(&self, task: u64, status: ReceiptStatus) -> bool {
        use ReceiptStatus::{Cancelled, Dropped, Interrupted};
        let its = self.task.as_ref().filter(|its| its.id == task);
        its.is_some_and(|its| its.state == TaskState::Ended)
            && matches!(status, Cancelled | Interrupted | Dropped)
    }

    /// What the gate's stop is: the user's, unless the shell said that it can no longer tell
    /// their input from its own, for which the gate stops agents the same way. A paused task has
    /// no agent it could stop: there it is the user's.
    pub(in crate::session) fn stopped_by(&self) -> StoppedBy {
        if self.input_unseen.is_some() && !self.paused() {
            StoppedBy::InputUnseen
        } else {
            StoppedBy::User
        }
    }

    /// Whether the task's agents have let go of the mouse and the keyboard themselves, for a question
    /// (`questions.rs`), until a job is over (`jobs.rs`) or the first of a policy is written
    /// (`policy/writer.rs`), or none of those at work has them (`written.rs`): the user's hand on them
    /// takes nothing over then.
    pub(in crate::session) fn has_let_go(&self) -> bool {
        self.gives_way_for_a_question().is_some()
            || self.waits_for_a_job()
            || self.policy_is_written()
            || self.right_is_free()
    }

    /// The user has control, or nobody may act: the task under way ends, as stopped, with the
    /// reason in words for the user. Nothing of it waits to go on; what the user asks for next
    /// is a new task.
    pub(in crate::session) fn stop_task(&mut self, by: StoppedBy) {
        let text = self.client_stops(by);
        let Some(task) = self.task.as_ref() else {
            return;
        };
        match (task.state, by) {
            (TaskState::Running | TaskState::Watching { .. }, _)
            | (TaskState::WaitingUser, StoppedBy::User | StoppedBy::InputUnseen)
            | (TaskState::Paused { .. }, StoppedBy::User) => {}
            // A question stays on the screen when the user reaches for the keyboard to answer
            // it; the right to act is asked for again once they have. A paused task stands still
            // already.
            _ => return,
        }
        if self.rules().pauses && by != StoppedBy::User {
            return self.keeps_on(by);
        }
        self.break_off(Break::Halt);
        self.end_task(TaskPhase::Stopped(by), text);
    }

    /// Ends what a client does by itself, beside any task, and says why in words for the user.
    pub(in crate::session) fn client_stops(&mut self, by: StoppedBy) -> Wording {
        let text = match by {
            // Its detail was shown when it came.
            StoppedBy::InputUnseen => say!("end.input_unseen"),
            _ => self.stopped_in_words(by),
        };
        self.operation_ends_as(TaskPhase::Stopped(by), text.clone());
        text
    }

    /// What stopped or paused the task under way, in words for the user.
    pub(in crate::session) fn stopped_in_words(&self, by: StoppedBy) -> Wording {
        match by {
            StoppedBy::Takeover => say!("end.takeover"),
            StoppedBy::User => say!("end.stopped"),
            StoppedBy::Permission => say!("end.permission"),
            StoppedBy::Displays => say!("end.displays"),
            StoppedBy::InputUnseen => match self.input_unseen.clone().flatten() {
                Some(why) => say!("end.input_unseen_as", why = why),
                None => say!("end.input_unseen"),
            },
            StoppedBy::ScreenUnseen => {
                match self.capture_down.as_ref().and_then(|down| down.why.clone()) {
                    Some(why) => say!("end.unseen_as", why = why),
                    None => say!("end.unseen"),
                }
            }
            StoppedBy::Client => unreachable!("a client's stop names the client"),
            StoppedBy::Limit => {
                (self.task.as_ref()).map_or(Wording::default(), Task::limit_in_words)
            }
            StoppedBy::Broke => {
                (self.task.as_ref()).map_or(Wording::default(), |task| task.broke.clone())
            }
        }
    }
}

/// How a task stands, for a client outside the shell.
pub(in crate::session) fn report(task: &Task) -> TaskReport {
    let phase = match &task.ended {
        Some((phase, ..)) => *phase,
        None => match task.state {
            TaskState::Running | TaskState::Watching { .. } => TaskPhase::Running,
            TaskState::WaitingUser => TaskPhase::WaitingUser,
            TaskState::Paused { by, .. } => TaskPhase::Paused(by),
            TaskState::Ended => unreachable!("a task ends with how it ended"),
        },
    };
    let until = task
        .ended
        .as_ref()
        .map_or_else(Instant::now, |(_, _, at)| *at);
    TaskReport {
        id: task.id,
        text: task.text.clone(),
        phase,
        said: task.said.clone(),
        ended_with: task
            .ended
            .as_ref()
            .map(|(_, text, _)| text.clone())
            .filter(|text| !text.is_empty()),
        ms: (until - task.began).as_millis() as u64,
    }
}
