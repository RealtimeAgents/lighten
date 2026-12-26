//! The requests to models that are out: the one way each of them goes, from when it is made until
//! what it cost is known. Whoever makes one is its [`Owner`], and says three things of it: that it
//! is made ([`Session::out`]), that it is over ([`Session::over`]), or that it is cut
//! ([`Session::cut`]). What has to follow each time follows here: money is set aside and let go
//! again, the reply is read, the cost goes to the books, and the records and the card hear of it.
//! What a reply means, and when a request is to be cut, is its owner's.

use std::collections::BTreeMap;

use futures_util::StreamExt;
use ra_model::{Error, Event, Reply};
use ra_protocol::FrameId;
use serde_json::{Value, json};
use tokio::task::AbortHandle;

use crate::ability::Purse;
use crate::progress::{CutReason, RequestKind, Step};
use crate::session::{Call, End, Inner, Run, Session, error_record};

pub(in crate::session) struct Requests {
    /// By their numbers.
    out: BTreeMap<u64, Out>,
    /// What is set aside for them.
    purse: Purse,
}

/// Whose a request is: who is given what comes of it ([`Session::on_model`]).
#[derive(Clone, Copy)]
pub(in crate::session) enum Owner {
    /// The reply an agent writes, or the one it races with, of its backup model.
    Reply,
    /// A guess at what the user is saying (`speculation.rs`).
    Guess,
    /// What the user said to a paused task (`pause_talk.rs`).
    Talk,
    /// What the code of a team asks for its steps (`replaced.rs`).
    Team,
    /// A question, whose ability reads the answer itself (`asks.rs`).
    Question,
}

/// A request that is out.
struct Out {
    owner: Owner,
    /// The agent whose records and whose books carry it.
    agent: usize,
    /// The frame it was made on.
    basis: Option<FrameId>,
    /// The task on whose card it is; `None` when the user is not shown it.
    shown: Option<u64>,
    /// Breaks off the reading of its reply. Nobody else has this: neither the records nor the
    /// money set aside would hear of it.
    reader: AbortHandle,
    /// It was cut, and is let run to its end for what it costs: its record, as far as it goes.
    cut: Option<Value>,
}

/// A request to make.
pub(in crate::session) struct Making {
    pub(in crate::session) owner: Owner,
    pub(in crate::session) agent: usize,
    /// The name of the model it is for.
    pub(in crate::session) model: String,
    /// The most it can cost, which is set aside while it is out; `None` where nothing is.
    pub(in crate::session) most: Option<f64>,
    pub(in crate::session) basis: Option<FrameId>,
    /// For one the user is shown: what it is, and the reply it is about.
    pub(in crate::session) step: Option<(RequestKind, Option<String>)>,
    pub(in crate::session) reply: Reading,
}

/// Who reads the reply to a request.
pub(in crate::session) enum Reading {
    /// It is read here, and its owner is given it piece by piece ([`Session::on_model`]).
    Here(Reply),
    /// An ability does, and is broken off by this.
    Elsewhere(AbortHandle),
}

/// What becomes of the stream of a request that is cut.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::session) enum Stream {
    /// It is broken off, and what it cost stays unknown.
    BrokenOff,
    /// It is let run to its end for what it cost, which comes last.
    RunsOn,
    /// There is none any more: the time it had is over, as its owner says in the record.
    Overdue,
}

impl Requests {
    pub(in crate::session) fn new(budget_usd: Option<f64>) -> Self {
        Self {
            out: BTreeMap::new(),
            purse: Purse::new(budget_usd),
        }
    }

    /// Whether one is out that is on the card of task `task`: its books wait for what it costs.
    pub(in crate::session) fn open(&self, task: u64) -> bool {
        self.out.values().any(|out| out.shown == Some(task))
    }

    /// The task on whose card the reply to the request `id` is followed, unless it was cut.
    pub(in crate::session) fn on_card(&self, id: u64) -> Option<u64> {
        let out = self.out.get(&id).filter(|out| out.cut.is_none())?;
        out.shown
    }

    /// Whether anything is set aside.
    pub(in crate::session) fn costs(&self) -> bool {
        self.purse.held() > 0.0
    }

    /// The request `to` was made beside `from` and goes on without it: what was set aside for the
    /// two is for that one from now on.
    pub(in crate::session) fn passes(&mut self, from: u64, to: u64) {
        self.purse.pass(from, to);
    }

    /// The request `id` asks no model after all: its reply is made by the code of its agent's team.
    pub(in crate::session) fn not_made(&mut self, id: u64) {
        self.purse.settle(id);
    }

    /// Breaks the request `id` off, if it is out, and nobody hears of it: neither the records nor
    /// the card.
    pub(in crate::session) fn unsaid(&mut self, id: u64) {
        if let Some(out) = self.let_go(id) {
            out.reader.abort();
        }
    }

    fn let_go(&mut self, id: u64) -> Option<Out> {
        self.purse.settle(id);
        self.out.remove(&id)
    }
}

impl Session {
    /// Whether as much as a request can cost at `most` is left of the budget beside those out.
    /// Whoever can do without its request asks this first; the others ask while anything is left.
    pub(in crate::session) fn is_left(&self, most: Option<f64>) -> bool {
        (self.requests.purse).fits(self.config.spent.so_far(), most)
    }

    /// A request goes out, under the number after `next_run`.
    pub(in crate::session) fn out(&mut self, making: Making) -> Call {
        self.next_run += 1;
        let id = self.next_run;
        let agent = making.agent;
        self.requests.purse.hold(id, making.most);
        let reader = match making.reply {
            Reading::Here(reply) => self.read(id, reply),
            Reading::Elsewhere(reader) => reader,
        };
        let call = Call {
            model: making.model,
            ..self.call(agent, id)
        };
        let shown = making.step.map(|(kind, of)| {
            self.step_request(agent, &call, kind, of);
            call.task
        });
        let out = Out {
            owner: making.owner,
            agent,
            basis: making.basis,
            shown,
            reader,
            cut: None,
        };
        self.requests.out.insert(id, out);
        call
    }

    /// Reads a model's reply in a task of its own, and returns what cancels it.
    fn read(&self, id: u64, mut stream: Reply) -> AbortHandle {
        let inner = self.inner.clone();
        let reader = tokio::spawn(async move {
            while let Some(item) = stream.next().await {
                let item = Some(item);
                if inner.send(Inner::Model { id, item }).is_err() {
                    return;
                }
            }
            let _ = inner.send(Inner::Model { id, item: None });
        });
        reader.abort_handle()
    }

    /// A piece of the reply to the request `id`, for its owner; `None` when its stream is over.
    pub(in crate::session) fn on_model(&mut self, id: u64, item: Option<Result<Event, Error>>) {
        // Of one that is over or was broken off, something may still have been on its way.
        let Some(out) = self.requests.out.get(&id) else {
            return;
        };
        match out.owner {
            _ if out.cut.is_some() => self.runs_out(id, item),
            Owner::Reply => self.on_reply(out.agent, id, item),
            Owner::Guess => self.on_guess(id, item),
            Owner::Talk => self.on_talk(item),
            Owner::Team => self.on_step_asked(id, item),
            Owner::Question => unreachable!("its ability reads it"),
        }
    }

    /// The guess `run` is the reply agent `i` writes from now on. The user is shown it from here,
    /// with what it had done by now; `cost_usd` is what it cost, once it is over.
    pub(super) fn adopted(&mut self, i: usize, run: &Run, cost_usd: Option<f64>) {
        let (task, reply_id) = (run.call.task, run.call.reply_id.clone());
        self.step_request(i, &run.call, RequestKind::Guess, None);
        if run.first_text.is_some() {
            self.step(task, Step::FirstText { reply_id });
        }
        match self.requests.out.get_mut(&run.call.id) {
            Some(out) => (out.owner, out.shown) = (Owner::Reply, Some(task)),
            None => self.step_end(task, &run.call.reply_id, cost_usd, run.error.as_ref()),
        }
    }

    /// The request `call` is over, and how. Its record has `more` beside what every record of a
    /// request has. `first` is what its owner does with it, and with what it cost where the
    /// provider said, before the look at the budget, which may end the task.
    pub(in crate::session) fn over(
        &mut self,
        call: &Call,
        end: Result<End, Error>,
        more: Value,
        first: impl FnOnce(&mut Self, Option<f64>),
    ) {
        let record = self.record_of(call, more);
        self.request_ends(call.id, record, end.map_err(Some), first);
    }

    /// The request `call` is cut: nobody waits for its answer any more. `why` is for the card.
    /// Its record has `more`, as in [`Session::over`].
    pub(in crate::session) fn cut(
        &mut self,
        call: &Call,
        stream: Stream,
        why: Option<CutReason>,
        more: Value,
    ) {
        let record = self.record_of(call, more);
        let out = self.requests.out.get_mut(&call.id).expect("it is out");
        let shown = out.shown;
        match stream {
            Stream::BrokenOff => self.broken_off(call.id, record),
            Stream::RunsOn => out.cut = Some(record),
            Stream::Overdue => {
                self.requests.unsaid(call.id);
                self.record(record);
            }
        }
        if let (Some(task), Some(why)) = (shown, why) {
            let cut = Step::Cut {
                reply_id: call.reply_id.clone(),
                why,
                cancelled: stream == Stream::BrokenOff,
            };
            self.step(task, cut);
        }
    }

    /// The session ends, and waits no longer for what the replies that were cut cost.
    pub(in crate::session) fn none_runs_on(&mut self) {
        let out = self.requests.out.iter_mut();
        // The questions are asked for theirs (`Session::asks_break`).
        let out = out.filter(|(_, out)| !matches!(out.owner, Owner::Question));
        let cut = out.filter_map(|(id, out)| Some((*id, out.cut.take()?)));
        for (id, record) in cut.collect::<Vec<_>>() {
            self.broken_off(id, record);
        }
    }

    /// Something of a reply that was cut: its end alone counts, for what it cost.
    fn runs_out(&mut self, id: u64, item: Option<Result<Event, Error>>) {
        let end = match item {
            Some(Ok(Event::End { at, stop, usage })) => Ok((at, stop, usage)),
            Some(Ok(_)) => return,
            Some(Err(error)) => Err(Some(error)),
            None => Err(None),
        };
        let cut = self
            .requests
            .out
            .get_mut(&id)
            .and_then(|out| out.cut.take());
        self.request_ends(id, cut.expect("the caller saw it"), end, |_, _| {});
    }

    /// What the records say of the request `call`, with `more` from its owner.
    fn record_of(&mut self, call: &Call, more: Value) -> Value {
        let out = self.requests.out.get_mut(&call.id).expect("it is out");
        let (agent, basis, cut) = (out.agent, out.basis, out.cut.take());
        let mut record = cut.unwrap_or_else(|| self.call_record(agent, call, basis));
        let (Value::Object(all), Value::Object(more)) = (&mut record, more) else {
            unreachable!("a record has names");
        };
        all.extend(more);
        record
    }

    /// `Err(None)`: its stream closed without an end.
    fn request_ends(
        &mut self,
        id: u64,
        mut record: Value,
        end: Result<End, Option<Error>>,
        first: impl FnOnce(&mut Self, Option<f64>),
    ) {
        let out = self.requests.let_go(id).expect("it is out");
        let (cost_usd, error) = match end {
            Ok(end) => (self.book(&mut record, end), None),
            Err(error) => (None, error),
        };
        if let Some(error) = &error {
            record["error"] = error_record(error);
        }
        self.record(record);
        if let Some(task) = out.shown {
            self.step_end(task, &reply_id(id), cost_usd, error.as_ref());
        }
        first(self, cost_usd);
        self.mind_the_budget();
    }

    /// The card hears that the reply `reply_id` is over: what it cost, where that is known, or why
    /// it failed.
    pub(in crate::session) fn step_end(
        &mut self,
        task: u64,
        reply_id: &str,
        cost_usd: Option<f64>,
        error: Option<&Error>,
    ) {
        let end = Step::ReplyEnd {
            reply_id: reply_id.to_string(),
            cost_usd,
            error: error.map(Error::words),
        };
        self.step(task, end);
    }

    fn broken_off(&mut self, id: u64, mut record: Value) {
        self.requests.unsaid(id);
        record["cancelled"] = json!(true);
        self.record(record);
    }
}

/// What the records and the card call the reply to the request `id`.
pub(in crate::session) fn reply_id(id: u64) -> String {
    format!("r{id}")
}
