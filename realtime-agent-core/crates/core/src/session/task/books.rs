//! Several agents on one task: who has the right to act, what is counted of the one that has it,
//! what those that look on are told it did, and each agent's time and cost per task, for the
//! records. Who works, and when the right goes elsewhere, the members say (`written.rs`,
//! [`crate::member`]).

use std::collections::VecDeque;
use std::time::Duration;

use ra_protocol::{Reason, ReceiptStatus};
use ra_words::{Wording, say};
use serde_json::{Value, json};
use tokio::time::Instant;

use super::of_task::When;
use crate::Wake;
use crate::classes::Mode;
use crate::member::Did;
use crate::progress::{RightMoved, Step};
use crate::session::request::tell::Whom;
use crate::session::{Cut, Last, ResultLine, Session, What};

/// The most of the acting agent's commands an agent that watches is told of at once; older ones
/// are left out. Some two replies' worth, which keeps a watcher's request short.
const TOLD_LINES: usize = 12;

pub(in crate::session) struct Books {
    /// Per agent, as the session's agents.
    counts: Vec<Counts>,
    /// Per agent: of an agent that may not act, the acting agents' commands it has not been told
    /// of, each with the agent that wrote it, and how many older ones were left out.
    told: Vec<(VecDeque<(usize, String)>, usize)>,
    of_task: Option<TaskBooks>,
}

/// What is counted of one agent while it holds the right ([`Did::Round`]).
struct Counts {
    refusals: u32,
    still: u32,
    /// The last time it moved the task on, or began anew.
    since: Instant,
    /// The reply whose end was counted last.
    judged: Option<String>,
}

impl Counts {
    fn new() -> Self {
        Self {
            refusals: 0,
            still: 0,
            since: Instant::now(),
            judged: None,
        }
    }

    fn anew(&mut self) {
        self.refusals = 0;
        self.still = 0;
        self.since = Instant::now();
    }
}

/// One task's time and cost, by agent.
struct TaskBooks {
    task: u64,
    began: Instant,
    /// Per agent, the time it was the session's acting agent.
    held: Vec<Duration>,
    actor: usize,
    since: Instant,
    ended: Option<Instant>,
    /// Per agent, what its requests cost, when a provider said.
    cost: Vec<Option<f64>>,
    requests: Vec<u32>,
    /// Per agent, what of both was its backup model's.
    backup: Vec<(u32, Option<f64>)>,
    written: bool,
}

impl Books {
    pub(in crate::session) fn new(agents: usize) -> Self {
        Self {
            counts: (0..agents).map(|_| Counts::new()).collect(),
            told: vec![(VecDeque::new(), 0); agents],
            of_task: None,
        }
    }
}

impl Session {
    // ---- hooks ----

    /// A task began: the agents that look on from its start look. Where a member written in code has
    /// the tasks, it says who works.
    pub(in crate::session) fn watchers_wake(&mut self) {
        if self.members.on() {
            return;
        }
        for (i, agent) in self.agents.iter_mut().enumerate() {
            if i != self.actor && agent.config.wake.contains(&Wake::TaskStart) {
                agent.mind.wakes();
            }
        }
    }

    /// Task `task` begins at `began`: the counts begin anew, and its books open; the books of the
    /// one before are written now, as far as they got.
    pub(in crate::session) fn books_begin(&mut self, task: u64, began: Instant) {
        self.write_books();
        self.books_anew(task, began);
    }

    fn books_anew(&mut self, task: u64, began: Instant) {
        let books = &mut self.books;
        for counts in &mut books.counts {
            *counts = Counts::new();
        }
        for told in &mut books.told {
            *told = (VecDeque::new(), 0);
        }
        let n = self.agents.len();
        books.of_task = Some(TaskBooks {
            task,
            began,
            held: vec![Duration::ZERO; n],
            actor: self.actor,
            since: began,
            ended: None,
            cost: vec![None; n],
            requests: vec![0; n],
            backup: vec![(0, None); n],
            written: false,
        });
    }

    /// The task ended at `at`, the instant its end step says.
    pub(in crate::session) fn books_end(&mut self, at: Instant) {
        if let Some(books) = self.books.of_task.as_mut().filter(|b| b.ended.is_none()) {
            books.held[books.actor] += at - books.since;
            books.since = at;
            books.ended = Some(at);
        }
    }

    /// The policy of the acting agent (`policy/mod.rs`) ran the action of this `line`: the time it
    /// acts is not taken for the agent doing nothing, and those that watch are told of it as of the
    /// agent's own.
    pub(in crate::session) fn policy_ran(&mut self, line: &str) {
        self.books.counts[self.actor].anew();
        self.tell_watchers(&[format!("{line} -> done, by the policy acting for it")]);
    }

    /// The agents that look on are told what the acting one did, and what became of it.
    fn tell_watchers(&mut self, lines: &[String]) {
        let i = self.actor;
        for (j, agent) in self.agents.iter().enumerate() {
            if j == i || agent.config.may_act && !self.members.looks_on(j) {
                continue;
            }
            let (told, left_out) = &mut self.books.told[j];
            told.extend(lines.iter().map(|line| (i, line.clone())));
            while told.len() > TOLD_LINES {
                told.pop_front();
                *left_out += 1;
            }
        }
    }

    /// The counts of agent `i` begin anew.
    pub(in crate::session) fn count_anew(&mut self, i: usize) {
        self.books.counts[i].anew();
    }

    /// Each command of a reply, with what became of it in words.
    pub(in crate::session) fn lines(&self, last: &Last) -> Vec<String> {
        let (results, _, _) = self.results(last);
        let line = |result: &ResultLine| format!("{} -> {}", result.line, result.outcome);
        results.iter().map(line).collect()
    }

    /// A request of agent `i` was made for task `task`.
    pub(super) fn books_requested(&mut self, i: usize, task: u64) {
        if let Some(books) = self.books.of_task.as_mut().filter(|b| b.task == task) {
            books.requests[i] += 1;
        }
    }

    /// As [`Session::books_requested`], for a request to `model`: the agent's own or another.
    pub(in crate::session) fn books_asked(&mut self, i: usize, task: u64, model: &str) {
        self.books_requested(i, task);
        let backup = self.agents[i].is_backup(model);
        if let Some(books) = self
            .books
            .of_task
            .as_mut()
            .filter(|b| b.task == task && backup)
        {
            books.backup[i].0 += 1;
        }
    }

    /// What a reply cost, by the agent its record names, goes to the books of the task its
    /// record names, while they are open. A reply of the task before, whose cost comes after
    /// the next task began, is not put on that one's books.
    pub(in crate::session) fn books_spent(&mut self, record: &Value, cost: f64) {
        let Some(i) = self
            .agents
            .iter()
            .position(|agent| record["agent"] == agent.config.name.as_str())
        else {
            return;
        };
        let backup = (record["model"].as_str()).is_some_and(|name| self.agents[i].is_backup(name));
        if let Some(books) = self
            .books
            .of_task
            .as_mut()
            .filter(|books| record["task"] == books.task)
        {
            books.cost[i] = Some(books.cost[i].unwrap_or(0.0) + cost);
            if backup {
                books.backup[i].1 = Some(books.backup[i].1.unwrap_or(0.0) + cost);
            }
        }
    }

    /// Agent `i` is to be asked now. One that does not act is first told what the acting agents did
    /// since its last request.
    pub(in crate::session) fn before_request(&mut self, i: usize) {
        if self.acts_now(i) {
            return;
        }
        let (lines, left_out) = &mut self.books.told[i];
        if !lines.is_empty() {
            let mut note = String::new();
            let mut by = None;
            for (j, line) in lines.drain(..) {
                if by != Some(j) {
                    let name = &self.agents[j].config.name;
                    note.push_str(&match by {
                        None => format!("What `{name}` did since you last looked:\n"),
                        Some(_) => format!("Then `{name}` acted:\n"),
                    });
                    if by.is_none() && *left_out > 0 {
                        note.push_str(&format!("  ({left_out} earlier commands left out)\n"));
                    }
                    by = Some(j);
                }
                note.push_str(&format!("  {line}\n"));
            }
            note.pop();
            *left_out = 0;
            self.tell(Whom::Agent(i), note);
        }
    }

    /// The right moves to agent `to`, which acts from now on, for `why`.
    pub(in crate::session) fn move_right(&mut self, to: usize, why: RightMoved, detail: Wording) {
        self.policies_over(&say!("why.other_agent"));
        let from = self.actor;
        let now = Instant::now();
        if let Some(books) = self.books.of_task.as_mut().filter(|b| b.ended.is_none()) {
            books.held[books.actor] += now - books.since;
            books.since = now;
            books.actor = to;
        }
        self.books.counts[to].anew();
        // It is asked again only when the right comes back, or as its own wake rules say.
        self.agents[from].mind.next = When::Rest;
        self.actor = to;
        // A reply it is writing as a helper ends here: it is asked anew, as the one that acts, on
        // a fresh screenshot.
        self.stop_run(to, Cut::Ended);
        self.agents[to].mind.wakes();
        let (agent, from) = (
            self.agents[to].config.name.clone(),
            self.agents[from].config.name.clone(),
        );
        let task = self.task.as_ref().map_or(0, |task| task.id);
        self.record(json!({
            "kind": "task",
            "event": "actor",
            "task": task,
            "agent": agent,
            "from": from,
            "why": why,
            "detail": detail,
        }));
        self.step(
            task,
            Step::Actor {
                agent,
                from,
                why,
                detail,
            },
        );
    }

    /// Agent `i` is the first to act in the task, whichever the configuration names first.
    pub(in crate::session) fn first_acts(&mut self, i: usize) {
        self.actor = i;
        if let Some(books) = self.books.of_task.as_mut() {
            books.actor = i;
        }
    }

    /// Writes the task's books once it has ended and nothing of it is still to come.
    pub(in crate::session) fn write_books_when_over(&mut self) {
        let Some(books) = self
            .books
            .of_task
            .as_ref()
            .filter(|b| b.ended.is_some() && !b.written)
        else {
            return;
        };
        let task = books.task;
        let open = self.requests.open(task)
            || self.agents.iter().any(|agent| {
                agent
                    .mind
                    .run
                    .as_ref()
                    .is_some_and(|run| run.call.task == task)
            });
        if !open {
            self.write_books();
        }
    }

    /// Writes the books of the latest task, if not yet: each agent's time as the acting agent, to
    /// the task's end or to now, and what its requests cost. The times are whole milliseconds
    /// that add up to the task's own.
    pub(in crate::session) fn write_books(&mut self) {
        let Some(books) = self.books.of_task.as_mut().filter(|b| !b.written) else {
            return;
        };
        books.written = true;
        let end = match books.ended {
            Some(end) => end,
            None => {
                let now = Instant::now();
                books.held[books.actor] += now - books.since;
                now
            }
        };
        // Each agent's share is its place in the running total, rounded down, less the one
        // before: the shares add up to the total rounded down, as the task's end step has it.
        let mut total = Duration::ZERO;
        let mut before = 0;
        let mut agents = Vec::new();
        for (i, agent) in self.agents.iter().enumerate() {
            total += books.held[i];
            let at = total.as_millis();
            let mut share = json!({
                "name": agent.config.name,
                "model": agent.config.model_name(),
                "ms": (at - before) as u64,
                "cost_usd": books.cost[i],
                "requests": books.requests[i],
            });
            if let Some(title) = &agent.config.title {
                share["title"] = json!(title);
            }
            // What of these was not its own model's, but its backup's.
            if let (Some(backup), (requests @ 1.., cost)) = (&agent.backup, books.backup[i]) {
                share["backup"] = json!({
                    "model": backup.model.name(),
                    "cost_usd": cost,
                    "requests": requests,
                });
            }
            agents.push(share);
            before = at;
        }
        let spent = books.cost.iter().flatten().copied().reduce(|a, b| a + b);
        let mut record = json!({
            "kind": "task",
            "event": "agents",
            "task": books.task,
            "ms": (end - books.began).as_millis() as u64,
            "cost_usd": spent,
            "agents": agents,
        });
        // For the one who looks at it later: how it was done, and in how many rounds.
        if let Some(team) = (self.config.chosen.iter()).find(|team| team.mode == Mode::Normal) {
            record["team"] = json!({"name": team.name, "title": team.called()});
        }
        if let Some(task) = self.task.as_ref().filter(|task| task.id == books.task) {
            record["rounds"] = json!(task.rounds());
        }
        self.record(record);
    }

    /// Deliberate waits do not count towards the idle limit or as failed attempts.
    pub(in crate::session) fn reset_after_wait(&mut self) {
        self.books.counts[self.actor].anew();
        let mind = &mut self.agents[self.actor].mind;
        mind.moved();
        mind.wakes();
        self.agent_did(self.actor, || Did::Waited);
    }

    // ---- the rest ----

    /// Before the acting agent is asked again: its last reply is counted, once, and those who look
    /// on and those it works for are told what became of it.
    pub(in crate::session) fn count_last(&mut self) {
        let i = self.actor;
        if !self.acts_now(i) || !self.ready(i) {
            return;
        }
        self.weigh(i);
        self.count_reply(i);
    }

    /// The same for a reply of agent `i`'s that is over, whoever asks it next.
    pub(in crate::session) fn count_reply(&mut self, i: usize) {
        let Some(last) = self.agents[i]
            .mind
            .last
            .as_ref()
            .filter(|last| !last.reported)
        else {
            return;
        };
        if self.books.counts[i].judged.as_ref() == Some(&last.reply_id) {
            return;
        }
        let reply_id = last.reply_id.clone();
        let lines = self.lines(last);
        let mut refusals = self.books.counts[i].refusals;
        let mut changed = false;
        let mut ran = 0;
        for cmd in &last.cmds {
            let What::Action(id) = &cmd.what else {
                continue;
            };
            let Some(track) = self.world.actions.get(id) else {
                continue;
            };
            let Some(fin) = &track.fin else {
                continue;
            };
            if fin.status == ReceiptStatus::Applied {
                refusals = 0;
                ran += 1;
                changed |= track.has_changed() == Some(true);
            } else if matches!(
                fin.reason,
                Some(
                    Reason::StaleTarget | Reason::NotInFront | Reason::Repeated | Reason::NoEffect
                )
            ) {
                refusals += 1;
            }
        }
        // A reply the user or the screen cut short is not the agent's doing, and one that kept a
        // new note moved on what it knows.
        let counted = !last.noted
            && !matches!(
                last.cut,
                Some(Cut::Steered | Cut::Lost | Cut::Changed | Cut::Taken)
            );
        // What the user said since begins the counts anew.
        let said = self.task.as_ref().map_or(0, |task| task.user.len());
        let said_more = said > self.agents[i].mind.seen_user;
        let counts = &mut self.books.counts[i];
        counts.judged = Some(reply_id);
        counts.refusals = refusals;
        if changed {
            counts.still = 0;
            counts.since = Instant::now();
        } else if counted {
            counts.still += 1;
        }
        if said_more {
            counts.anew();
        }
        self.tell_watchers(&lines);
        if self.members.on() {
            let last = self.agents[i].mind.last.as_mut().expect("seen above");
            last.told = true;
            let counts = &self.books.counts[i];
            let round = Did::Round {
                lines,
                ran,
                refused: counts.refusals,
                changed,
                idle: counts.still,
                still: counts.since.elapsed(),
            };
            self.round_over(i, || round);
        }
    }

    /// What became of agent `i`'s last reply, after `head`, when it has not been told; the reply
    /// counts as told from now on: it is old news when the agent acts again.
    pub(in crate::session) fn last_commands(&mut self, i: usize, head: &str) -> String {
        let Some(last) = self.agents[i]
            .mind
            .last
            .as_ref()
            .filter(|last| !last.reported)
        else {
            return String::new();
        };
        let (results, _, _) = self.results(last);
        let mut text = String::new();
        if !results.is_empty() {
            text.push_str(&format!(" {head}"));
            for result in results {
                text.push_str(&format!("\n  {} -> {}", result.line, result.outcome));
            }
        }
        if let Some(last) = self.agents[i].mind.last.as_mut() {
            last.reported = true;
        }
        text
    }
}
