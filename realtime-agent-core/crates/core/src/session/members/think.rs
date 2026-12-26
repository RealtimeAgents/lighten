//! The rounds of an agent without a model: a team that thinks up its steps itself
//! ([`crate::round::Round::think`]). It is asked where another's model would be, and its lines are
//! read by the reader of a reply, one at a time: the next is asked for once the one before went out.
//! So the permit, the gate, new words, a pause, the stop key and the limits hold for them as for a
//! model's; what is its own is here.
//!
//! What it asks models is its own too, and lives as long as the user's task: a round that ends, or is
//! cut short, drops only its steps ([`Replaced::no_task`]).

use std::task::{Context, Poll};
use std::time::Duration;

use futures_util::StreamExt;
use ra_commands::Points;
use ra_model::{Event, Model, Observation, Request, Stop};
use ra_protocol::{Cancel, CancelTarget, CoreMessage, ReceiptStatus};
use ra_words::say;
use serde_json::{Value, json};
use tokio::time::Instant;

use super::replaced::{Happened, Replaced};
use crate::cx::{Cx, NoAnswer, Order, Work};
use crate::progress::{CutReason, RequestKind, Step};
use crate::round::{Given, Info, Line, Steps};
use crate::session::live::Basis;
use crate::session::task::of_task::When;
use crate::session::{
    Call, Cmd, Cut, Fed, Flow, Run, Session, TaskState, Timer, What, Which, feed,
};

/// A round in which nothing was done is followed by another once the screen has changed, or after
/// this long.
const LOOKS_AGAIN: Duration = Duration::from_secs(1);

/// A round under way.
pub(in crate::session) struct Thinking {
    run: u64,
    agent: usize,
    steps: Steps,
    /// The line before went out: the next is waited for.
    wants: bool,
}

impl Thinking {
    pub(in crate::session) fn is(&self, run: u64) -> bool {
        self.run == run
    }
}

/// A round that said `done` or `fail` is over when its steps are, or when no further line of the
/// answer has come for this long: a team may go on looking for as long as it lives.
const ANSWER_ENDS: Duration = Duration::from_secs(3);

/// What the reader of such a round knows of its lines, beside what it knows of a model's.
#[derive(Default)]
pub(in crate::session) struct Lines {
    /// The one that is read, and how many commands there were before it.
    line: Option<(Line, usize)>,
    /// The actions that take nothing with them when they are not carried out, by their ids.
    apart: Vec<String>,
    /// When the last one was read.
    read: Option<Instant>,
    /// The step about its policy whose end is waited for: a change is being tried.
    policy: Option<String>,
}

impl Run {
    fn line_read(&self) -> Option<&Line> {
        let lines = self.thinks.as_ref()?;
        lines.line.as_ref().map(|(line, _)| line)
    }

    /// The next step waits until it is known what came of this one, about its policy.
    pub(in crate::session) fn waits_for_policy(&mut self, name: String) {
        let lines = self.thinks.as_mut().expect("it is of a team");
        lines.policy = Some(name);
    }

    pub(in crate::session) fn policy_waited_for(&mut self) -> Option<String> {
        self.thinks.as_mut()?.policy.take()
    }

    /// Whether the rest of the round is done though the line that is read is not.
    pub(in crate::session) fn goes_on(&self) -> bool {
        self.line_read().is_some_and(|line| line.go_on)
    }

    /// The reply that an action of the line that is read is of, for the gate, which drops the rest of
    /// a reply with an action that does not run. A line that takes nothing with it is one by itself.
    pub(in crate::session) fn reply_of_line(&self) -> String {
        let line = self.thinks.as_ref().and_then(|lines| lines.line.as_ref());
        match line.filter(|(line, _)| line.go_on) {
            Some((_, from)) => format!("{}.{from}", self.call.reply_id),
            None => self.call.reply_id.clone(),
        }
    }

    /// Whether the line that is read is done though its place has changed.
    pub(in crate::session) fn anyway(&self) -> bool {
        self.line_read().is_some_and(|line| line.anyway)
    }

    /// Its lines are meant for the frame `on` from now on.
    fn is_meant_for(&mut self, on: Basis) {
        (self.basis, self.proposed_on) = (on.id, on.id);
        (self.numbers, self.geometry, self.screen) = (on.numbers, on.geometry, on.screen);
        self.call.space.image = on.geometry.image;
        self.frame_captured_us = on.captured_us;
        self.frame_sent_us = on.sent_us;
        self.frame_received = on.received;
    }

    /// Whether the points of the line that is read are where it lands, whatever lies there: those of
    /// a team, and not of a model it had write the line.
    pub(in crate::session) fn lands_as_given(&self) -> bool {
        self.line_read().is_some_and(|line| line.by.is_none())
    }
}

impl Replaced {
    /// A round of agent `agent`, for its request `run`, begins with `info`; whether it has one.
    fn thinks(&mut self, agent: usize, run: u64, work: Work, info: Info) -> bool {
        let known = self.asks_as.iter().find(|(_, of)| *of == agent);
        let step = match known {
            Some((step, _)) => *step,
            None => {
                self.cx.step += 1;
                self.asks_as.push((self.cx.step, agent));
                self.cx.step
            }
        };
        let cx = Cx {
            step,
            agent,
            work: Some(work),
            ..self.cx.clone()
        };
        let Some(steps) = self.with(agent).a_round().think(&cx, info) else {
            return false;
        };
        self.thinking.push(Thinking {
            run,
            agent,
            steps,
            wants: true,
        });
        true
    }

    /// How the session's model `name` writes points, and what it is shown of the screen.
    fn writes(&self, name: &str) -> Option<(Points, Observation)> {
        let model = self.models.get(name)?;
        let points = crate::session::points(model.points());
        Some((points, model.observation().unwrap_or_default()))
    }

    /// The agent whose team asks by the number `step`, in the task under way.
    pub(in crate::session) fn team(&self, step: u64) -> Option<usize> {
        let team = self.asks_as.iter().find(|(of, _)| *of == step);
        team.map(|(_, agent)| *agent)
    }

    pub(super) fn waits_for_steps(&self) -> bool {
        self.thinking.iter().any(|one| one.wants)
    }

    pub(super) fn poll_steps(&mut self, cx: &mut Context<'_>) -> Poll<Happened> {
        for one in self.thinking.iter_mut().filter(|one| one.wants) {
            if let Poll::Ready(given) = one.steps.poll_next_unpin(cx) {
                one.wants = false;
                return Poll::Ready(Happened::Given(one.agent, one.run, given));
            }
        }
        Poll::Pending
    }

    /// The last line of the round `run` went out.
    fn wants_next(&mut self, run: u64) {
        let one = self.thinking.iter_mut().find(|one| one.run == run);
        one.expect("its reply is not over").wants = true;
    }

    /// The task is over: no team asks anything for it any more.
    pub(super) fn no_task(&mut self) {
        self.asks_as.clear();
        self.held.clear();
    }
}

impl Session {
    /// Agent `i`, which has no model, is asked for its next steps.
    pub(in crate::session) fn think(&mut self, i: usize) {
        let acts = self.acts_now(i);
        if !acts {
            self.looks_now(i);
        }
        let (info, token) = self.info(i);
        self.next_run += 1;
        let id = self.next_run;
        if !self.replaced.thinks(i, id, self.work, info) {
            let name = &self.agents[i].config.name;
            return self.breaks(say!("end.no_model", name = name));
        }
        let call = Call {
            sent: Some(Instant::now()),
            observation: Observation::Screenshot,
            before: self.app_before().map(|before| before.frame()),
            ..self.call(i, id)
        };
        let request = Step::Request {
            reply_id: call.reply_id.clone(),
            agent: self.agents[i].config.name.clone(),
            model: String::new(),
            called: None,
            kind: match acts {
                true => RequestKind::Act,
                false => RequestKind::Help,
            },
            of: None,
        };
        self.step(call.task, request);
        let task = call.task;
        let mut run = self.new_run(call, None, String::new(), acts);
        run.backup = self.asks_backup(i);
        run.thinks = Some(Box::default());
        if self.decides(i) {
            self.has_had_a_round(task);
        }
        self.begin(i, run, token, Vec::new());
    }

    /// Something comes of the round `id` of agent `i`.
    pub(super) fn on_given(&mut self, i: usize, id: u64, given: Option<Result<Given, NoAnswer>>) {
        let run = self.agents[i].mind.run.take_if(|run| run.call.id == id);
        let mut run = run.expect("its steps are dropped with it");
        let first = run.first_text.is_none();
        let at = Instant::now();
        let over = match given {
            Some(Ok(Given::Look(frame))) => {
                if let Some(on) = self.looked_at(i, frame) {
                    run.is_meant_for(on);
                }
                None
            }
            Some(Ok(Given::Line(line))) => {
                self.line_given(&mut run, line, at);
                None
            }
            Some(Ok(Given::Policy(policy))) => {
                run.first_text.get_or_insert(at);
                self.policy_step(i, &mut run, policy);
                None
            }
            Some(Err(none)) => Some(Err(none.error())),
            None => Some(Ok(Event::End {
                at,
                stop: Stop::Complete,
                usage: None,
            })),
        };
        let begins = first && run.first_text.is_some();
        let (task, reply_id) = (run.call.task, run.call.reply_id.clone());
        let record = over.map(|over| {
            feed(&mut run, Some(over));
            (self.round_record(i, &run), run.error.clone())
        });
        self.agents[i].mind.run = Some(run);
        if begins {
            let reply_id = reply_id.clone();
            self.step(task, Step::FirstText { reply_id });
        }
        if let Some((record, error)) = record {
            self.replaced.forget(id);
            self.record(record);
            self.step_end(task, &reply_id, None, error.as_ref());
        }
    }

    /// The team gives `line`: it is read as a model's that has just written it.
    fn line_given(&mut self, run: &mut Run, line: Line, at: Instant) {
        let writes = match &line.by {
            None => Some((Points::Pixels, Observation::Screenshot)),
            Some(by) => self.replaced.writes(by),
        };
        let Some((points, observation)) = writes else {
            let by = line.by.as_deref().unwrap_or_default();
            let why = format!("there is no model `{by}`, whose points it is to have");
            let text = line.text.clone();
            let flow = self.done(run, &text, What::Bad(why), Flow::Stop(Cut::NotRun));
            let lines = run.thinks.as_mut().expect("it is of a team");
            lines.line = Some((line, run.cmds.len() - 1));
            if let Flow::Stop(cut) = self.flow_of(run, flow) {
                run.stopped = Some(cut);
            }
            return;
        };
        run.call.space.points = points;
        run.call.observation = observation;
        if line.ask.is_some() {
            run.confirm = line.ask.clone();
        }
        let delta = format!("{}\n", line.text.trim_end());
        let lines = run.thinks.as_mut().expect("it is of a team");
        lines.line = Some((line, run.cmds.len()));
        match feed(run, Some(Ok(Event::Text { delta, at }))) {
            Fed::More => {}
            Fed::Ended(_) => unreachable!("a line is no end"),
        }
    }

    /// The reader has gone through what there was of the round of agent `i`: the line that was read
    /// is done with, one way or the other, and the next is asked for.
    pub(in crate::session) fn line_went(&mut self, i: usize, run: &mut Run) {
        if !run.backlog.is_empty() && run.stopped.is_none() {
            return;
        }
        let prepares = run.is_preparing();
        if run.answer.is_some() {
            self.after(ANSWER_ENDS, Timer::Tick);
        }
        let lines = run.thinks.as_mut().expect("the caller saw it");
        let went = lines.line.take();
        if went.is_some() {
            lines.read = Some(Instant::now());
        }
        let asks = (went.as_ref()).is_some_and(|(line, _)| line.ask.is_some());
        if let Some((line, _)) = went.as_ref().filter(|_| prepares) {
            self.has_prepared(i, line);
        } else if let Some((line, from)) = went {
            let cmds = &run.cmds[from..];
            if line.go_on {
                let ids = cmds.iter().filter_map(|cmd| match &cmd.what {
                    What::Action(id) => Some(id.clone()),
                    _ => None,
                });
                lines.apart.extend(ids);
            }
            self.has_stepped(i, cmds, &line);
        }
        // What was to be asked before a step is asked before no other.
        if asks {
            run.confirm = None;
        }
        let waits = (run.thinks.as_ref()).is_some_and(|lines| lines.policy.is_some());
        if run.stopped.is_none() && !run.ended && !waits {
            self.replaced.wants_next(run.call.id);
        }
    }

    /// The answers that no further line has come of for a while are whole, and their rounds over.
    pub(in crate::session) fn answers_whole(&mut self) {
        for i in 0..self.agents.len() {
            let run = self.agents[i].mind.run.as_ref();
            let whole = run.filter(|run| run.answer.is_some() && !run.ended);
            let read = whole.and_then(|run| Some((run.call.id, run.thinks.as_ref()?.read?)));
            if let Some((id, read)) = read
                && read.elapsed() >= ANSWER_ENDS
            {
                self.on_given(i, id, None);
            }
        }
    }

    /// How the reader goes on after a line of a team that came to `flow`. What is left of a line
    /// that was not done, as the text for a control that is not there, is not done either.
    pub(in crate::session) fn flow_of(&self, run: &mut Run, flow: Flow) -> Flow {
        match flow {
            Flow::Stop(Cut::NotRun | Cut::Parse) if run.goes_on() => {
                run.backlog.clear();
                Flow::Continue
            }
            flow => flow,
        }
    }

    /// Whether the rest of agent `i`'s round is done though its action `id` is not. What is left of
    /// the same line is not.
    pub(in crate::session) fn goes_on_without(&mut self, i: usize, id: &str) -> bool {
        let Some(run) = &mut self.agents[i].mind.run else {
            return false;
        };
        let Some(lines) = &run.thinks else {
            return false;
        };
        let of = |cmd: &Cmd| matches!(&cmd.what, What::Action(action) if action == id);
        let read = lines.line.as_ref();
        if read.is_some_and(|(line, from)| line.go_on && run.cmds[*from..].iter().any(of)) {
            run.backlog.clear();
            return true;
        }
        lines.apart.iter().any(|apart| apart == id)
    }

    /// Whether an action of the round `run` is still to be carried out: its `done` waits for that.
    pub(in crate::session) fn still_acts(&self, run: &Run) -> bool {
        let actions = &self.world.actions;
        run.cmds.iter().any(|cmd| match &cmd.what {
            What::Action(id) => actions.get(id).is_some_and(|track| track.fin.is_none()),
            _ => false,
        })
    }

    /// The round of agent `i`, which works at the task, is over, or what came of an action of its last one is
    /// known. After one that did something the next begins as after a model's reply. After any other
    /// it does once the screen is another than the one it saw at `saw`, or a while later: a team
    /// that finds nothing to do would be asked without a pause. `news`: something in it is for the
    /// next, which begins at once.
    pub(in crate::session) fn thought(&mut self, i: usize, saw: Instant, news: bool) {
        let last = self.agents[i].mind.last.as_ref().expect("it is over");
        // New words begin the next, and so does whoever gives the right to act again, or what it
        // waits for.
        let running = (self.task.as_ref()).is_some_and(|task| task.state == TaskState::Running);
        if !running || matches!(last.cut, Some(Cut::Steered | Cut::Lost | Cut::Taken)) {
            return;
        }
        for cmd in &last.cmds {
            let What::Action(id) = &cmd.what else {
                continue;
            };
            let track = self.world.actions.get(id).expect("it is of the last round");
            let fin = track.fin.as_ref();
            use ReceiptStatus::{Applied, Interrupted};
            if fin.is_none_or(|fin| matches!(fin.status, Applied | Interrupted)) {
                return;
            }
        }
        let mind = &mut self.agents[i].mind;
        if news {
            return mind.wakes();
        }
        mind.next = When::Later {
            at: Instant::now() + LOOKS_AGAIN,
            changed: Some(saw),
        };
        self.after(LOOKS_AGAIN, Timer::Tick);
    }

    /// An action of the round `reply_id` of agent `i` was not carried out, and that round was over.
    pub(in crate::session) fn thought_in_vain(&mut self, i: usize, reply_id: &str) {
        let mind = &self.agents[i].mind;
        let last = mind.last.as_ref().filter(|last| last.reply_id == reply_id);
        if let (Some(last), None, true) = (last, &mind.run, self.acts_now(i)) {
            self.thought(i, last.ended, false);
        }
    }

    /// Takes back what is still to be carried out of these commands of a round: by the round's number
    /// the gate would not drop those that stand apart.
    pub(in crate::session) fn takes_back(&self, cmds: &[Cmd]) {
        let open = cmds.iter().filter_map(|cmd| match &cmd.what {
            What::Action(id) => {
                let track = self.world.actions.get(id)?;
                track.fin.is_none().then(|| id.clone())
            }
            _ => None,
        });
        let action_ids: Vec<_> = open.collect();
        if !action_ids.is_empty() {
            self.send(CoreMessage::Cancel(Cancel {
                target: CancelTarget::Actions { action_ids },
            }));
        }
    }

    /// The round `run` of agent `i` is cut, which is no request that somebody would let run on.
    pub(in crate::session) fn round_cut(
        &mut self,
        i: usize,
        run: &Run,
        why: Option<CutReason>,
        now: Instant,
    ) {
        let mut record = self.round_record(i, run);
        record["read_until_core_ms"] = json!(self.ms(now));
        record["cancelled"] = json!(true);
        self.record(record);
        if let Some(why) = why {
            let cut = Step::Cut {
                reply_id: run.call.reply_id.clone(),
                why,
                cancelled: true,
            };
            self.step(run.call.task, cut);
        }
    }

    /// What the records say of a round. What was asked in it has records of its own.
    pub(super) fn round_record(&self, i: usize, run: &Run) -> Value {
        self.may_have_passwords(&run.text);
        let ms = |at: Option<Instant>| at.map(|at| self.ms(at));
        let mut record = json!({
            "kind": "round",
            "class": self.replaced.with(i).a_round().name(),
            "step": "think",
            "work": self.work.0,
            "agent": self.agents[i].config.name,
            "reply_id": run.call.reply_id,
            "task": run.call.task,
            "basis_frame": run.basis,
            "began_core_ms": ms(run.call.sent),
            "first_text_core_ms": ms(run.first_text),
            "text": ra_commands::memory::without(&run.text),
        });
        if let Some(frame) = run.call.before {
            record["before_frame"] = json!(frame);
        }
        if run.text_cut {
            record["text_cut"] = json!(true);
        }
        if let Some(error) = &run.error {
            record["error"] = crate::session::error_record(error);
        }
        record
    }

    // ---- what it asks ----

    /// Whether a question of a team waits: while the task is paused nobody is asked anything new. At
    /// the limit of its money it is paused with the first question that would be more.
    pub(super) fn holds_question(&mut self, order: &Order) -> bool {
        if !order.asks_a_model() {
            return false;
        }
        if !self.paused()
            && let Some(at) = self.limit(Which::Usd, 0)
        {
            self.stands_at(at);
        }
        self.paused()
    }

    /// The task goes on, and what was to be asked meanwhile is.
    pub(in crate::session) fn asks_again(&mut self) {
        for (step, order) in std::mem::take(&mut self.replaced.held) {
            if order.is_wanted() {
                self.on_order(step, order);
            }
        }
    }
}

/// In the place of the model of an agent that has none.
pub(in crate::session) struct Nobody;

impl Model for Nobody {
    fn name(&self) -> &str {
        ""
    }

    fn stream(&self, _: Request) -> ra_model::Reply {
        let why = "it has no model: its team thinks up what is done";
        let error = ra_model::Error::new(ra_model::ErrorKind::Refused, why);
        Box::pin(futures_util::stream::iter([Err(error)]))
    }
}
