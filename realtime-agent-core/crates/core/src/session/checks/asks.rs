//! The questions out ([`crate::ability`]): the one place where a question of the session's is put,
//! timed out and broken off; each of its requests goes the way of all (`requests.rs`). Whoever asks
//! says what it is for ([`Purpose`]) and does what follows from the answer: the check beside a
//! request (`check.rs`), the judge's (`judge.rs`), the pointing model's (`locate.rs`), which of
//! several controls is meant (`locate/which.rs`), the reviews of actions (`evidence.rs`) and those
//! of members written in code (`written.rs`).

use std::collections::BTreeMap;
use std::future::poll_fn;
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ra_model::{Error, Usage, Verdict};
use ra_protocol::FrameId;
use serde_json::{Value, json};
use tokio::time::Instant;

use super::evidence::Review;
use super::judge;
use crate::ability::{Ability, Answer, AskCx, Heard, Inquiry, NoAnswer, Said};
use crate::progress::{CutReason, RequestKind, Step};
use crate::session::members::written::Question;
use crate::session::request::requests::{Making, Owner, Reading, Stream};
use crate::session::task::breaks::Break;
use crate::session::{Call, End, Inner, Session, TaskState};

#[derive(Default)]
pub(in crate::session) struct Asks {
    /// By the id of the question, which is that of its first request.
    out: BTreeMap<u64, Open>,
}

/// A question to put.
pub(in crate::session) struct Put {
    pub(in crate::session) ability: Arc<dyn Ability>,
    pub(in crate::session) inquiry: Inquiry,
    /// The agent each request is for: its records and its task's books carry it.
    pub(in crate::session) agents: Vec<usize>,
    pub(in crate::session) basis: FrameId,
    /// How long there is for the answer; `None`: as long as the model's own limits allow.
    pub(in crate::session) limit: Option<Duration>,
    pub(in crate::session) purpose: Purpose,
    /// For a question the user is shown: what it is, and the reply it is about.
    pub(in crate::session) step: Option<(RequestKind, Option<String>)>,
}

/// What a question is for.
pub(in crate::session) enum Purpose {
    /// Beside the request of the agent it is asked for.
    Check,
    /// To the pointing model, for the target of this id.
    Point(u64),
    /// Which of the controls that fit it a target is, and what the agent called it.
    Which { target: u64, said: String },
    /// To the judge.
    Judge(Box<judge::Question>),
    /// Of a review.
    Review(Box<Review>),
    /// Of a member written in code.
    Member(Box<Question>),
    /// Nobody waits for it any more: it is let run to its end for its cost.
    TooLate,
}

/// The piece of work a question belongs to: the task, and how much the user had said in it. An
/// answer counts for that piece alone.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::session) struct Work {
    pub(in crate::session) task: u64,
    said: usize,
}

impl Purpose {
    /// Whether `by` breaks such a question off. A review goes with the work it is of
    /// ([`Session::new_work`]).
    fn broken(&self, by: Break<'_>) -> bool {
        match by {
            Break::Begins => matches!(self, Purpose::Check),
            Break::Pause | Break::Stop { .. } => match self {
                Purpose::Point(_) | Purpose::Judge(_) | Purpose::Which { .. } => true,
                // A member's is broken off with the work it was asked in, which neither ends.
                Purpose::Member(_) => false,
                Purpose::Check | Purpose::Review(_) | Purpose::TooLate => false,
            },
            Break::Left => match self {
                Purpose::Check
                | Purpose::Judge(_)
                | Purpose::Which { .. }
                | Purpose::Member(_)
                | Purpose::TooLate => true,
                Purpose::Point(_) | Purpose::Review(_) => false,
            },
            // What is out is let run for its cost: its answer is of other work, and counts for nothing.
            // A target's goes with the reply it is for.
            Break::Words | Break::Heard { .. } => false,
            Break::Halt | Break::Ends | Break::Ended | Break::Told => false,
        }
    }

    /// What the record of each request says it was for, when it is broken off; `None` for those
    /// the records say nothing of then.
    fn note(&self) -> Option<Value> {
        match self {
            Purpose::Check | Purpose::Point(_) | Purpose::Review(_) => None,
            Purpose::Which { said, .. } => Some(json!({"which": said})),
            Purpose::Judge(question) => Some(question.note()),
            Purpose::Member(question) => Some(question.note()),
            Purpose::TooLate => Some(json!({})),
        }
    }
}

/// A question that is out.
pub(in crate::session) struct Open {
    /// One, or as many as vote, by their numbers; where several may, until each is over.
    requests: BTreeMap<usize, Asked>,
    pub(in crate::session) work: Work,
    pub(in crate::session) purpose: Purpose,
}

pub(in crate::session) struct Asked {
    pub(in crate::session) agent: usize,
    pub(in crate::session) call: Call,
    pub(in crate::session) first_byte: Option<Instant>,
    /// What was written and how it ended, once it is over.
    pub(in crate::session) over: Option<(String, Result<End, Error>)>,
}

/// What came of a question that was one request.
pub(in crate::session) struct Over {
    pub(in crate::session) agent: usize,
    pub(in crate::session) call: Call,
    pub(in crate::session) work: Work,
    pub(in crate::session) first_byte: Option<Instant>,
    pub(in crate::session) text: String,
    pub(in crate::session) end: Result<End, Error>,
    /// None when it failed.
    pub(in crate::session) answers: Option<Vec<Answer>>,
}

impl Over {
    /// The answer to the first question.
    pub(in crate::session) fn answer(&self) -> Option<&Answer> {
        self.answers.as_deref().map(|answers| &answers[0])
    }
}

pub(in crate::session) enum Event {
    /// Of one of its requests, by its number.
    Heard(usize, Heard),
    Answered(Result<Vec<Answer>, NoAnswer>),
}

impl Asks {
    /// The ids of the reviews' requests that are not over.
    pub(super) fn reviewing(&self) -> impl Iterator<Item = u64> {
        let reviews = self.out.values();
        let reviews = reviews.filter(|open| matches!(open.purpose, Purpose::Review(_)));
        reviews.flat_map(|open| open.requests.values().map(|request| request.call.id))
    }

    /// The questions out to the judge.
    pub(super) fn judging(&self) -> impl Iterator<Item = (&Open, &judge::Question)> {
        self.out.values().filter_map(|open| match &open.purpose {
            Purpose::Judge(question) => Some((open, &**question)),
            _ => None,
        })
    }

    /// The questions out of members written in code.
    pub(in crate::session) fn members(&self) -> impl Iterator<Item = &Question> {
        self.out.values().filter_map(|open| match &open.purpose {
            Purpose::Member(question) => Some(&**question),
            _ => None,
        })
    }
}

impl Session {
    pub(in crate::session) fn work(&self) -> Work {
        let task = self.task.as_ref();
        Work {
            task: task.map_or(0, |task| task.id),
            said: task.map_or(0, |task| task.user.len()),
        }
    }

    /// Whether `work` still goes on: its task runs, and the user has said nothing more.
    pub(in crate::session) fn still_on(&self, work: Work) -> bool {
        let runs = (self.task.as_ref()).is_some_and(|task| task.state == TaskState::Running);
        runs && self.work() == work
    }

    /// Puts a question, and returns its id. What its requests can cost at most is held from now
    /// until what they did cost is known, but keeps none of them from being made: whoever asks
    /// here does so while anything is left of the budget. [`Purse::fits`] is for one that is to
    /// ask only when there is enough.
    pub(in crate::session) fn put_question(&mut self, put: Put) -> u64 {
        let id = self.next_run + 1;
        let bills = put.ability.bills(&put.inquiry);
        let inner = self.inner.clone();
        // The session's end is gone only when it is ending.
        let send = move |events| drop(inner.send(Inner::Asked { id, events }));
        // A request that is over, and the answers it settles, reach the session together: nothing
        // is done between the two.
        let over = Arc::new(Mutex::new(Vec::new()));
        let (hear, ends) = (send.clone(), over.clone());
        let cx = AskCx::new(move |request, heard| match heard {
            Heard::Over(..) => {
                (ends.lock().expect("no holder panics")).push(Event::Heard(request, heard))
            }
            _ => hear(vec![Event::Heard(request, heard)]),
        });
        let answers = put.ability.ask(cx, put.inquiry);
        let asking = tokio::spawn(async move {
            let mut answers = pin!(async {
                match put.limit {
                    None => answers.await,
                    Some(limit) => {
                        (tokio::time::timeout(limit, answers).await).unwrap_or(Err(NoAnswer::Late))
                    }
                }
            });
            poll_fn(|cx| {
                let answered = answers.as_mut().poll(cx);
                let mut events = std::mem::take(&mut *over.lock().expect("no holder panics"));
                let answered = answered.map(|answers| events.push(Event::Answered(answers)));
                if !events.is_empty() {
                    send(events);
                }
                answered
            })
            .await;
        });
        let mut requests = BTreeMap::new();
        for (nth, (bill, agent)) in bills.into_iter().zip(put.agents).enumerate() {
            let call = self.out(Making {
                owner: Owner::Question,
                agent,
                model: bill.model,
                most: bill.most,
                basis: Some(put.basis),
                step: put.step.clone(),
                reply: Reading::Elsewhere(asking.abort_handle()),
            });
            let asked = Asked {
                agent,
                call,
                first_byte: None,
                over: None,
            };
            requests.insert(nth, asked);
        }
        let open = Open {
            requests,
            work: self.work(),
            purpose: put.purpose,
        };
        self.asks.out.insert(id, open);
        id
    }

    pub(in crate::session) fn on_asked(&mut self, id: u64, events: Vec<Event>) {
        for event in events {
            self.asked(id, event);
        }
    }

    fn asked(&mut self, id: u64, event: Event) {
        // A question that was broken off may have been heard of before.
        let Some(open) = self.asks.out.get_mut(&id) else {
            return;
        };
        let (nth, heard) = match event {
            Event::Heard(nth, heard) => (nth, heard),
            Event::Answered(answers) => {
                let open = self.asks.out.remove(&id).expect("seen above");
                return self.answered(open, answers);
            }
        };
        let request = open.requests.get_mut(&nth).expect("it is not over yet");
        match heard {
            Heard::Sent(at) => request.call.sent = Some(at),
            Heard::FirstByte(at) => request.first_byte = Some(at),
            Heard::FirstText => {
                if let Some(task) = self.requests.on_card(request.call.id) {
                    let reply_id = request.call.reply_id.clone();
                    self.step(task, Step::FirstText { reply_id });
                }
            }
            Heard::Over(text, end) => match &mut open.purpose {
                // Of these several may be asked at once, and each is recorded as soon as it is over.
                Purpose::Review(review) => {
                    let over = (text, end);
                    let vote = review.vote(nth, Some(&over));
                    let request = open.requests.remove(&nth).expect("seen above");
                    self.voted(&request, vote, Some(over.1));
                }
                Purpose::Which { said, .. } => {
                    let more = json!({"which": said, "text": text});
                    let request = open.requests.remove(&nth).expect("seen above");
                    self.settle(&request.call, end, more);
                }
                _ => request.over = Some((text, end)),
            },
        }
    }

    /// A question has its answers, or will have none: whoever asked does what follows.
    fn answered(&mut self, open: Open, answers: Result<Vec<Answer>, NoAnswer>) {
        let (work, requests) = (open.work, open.requests);
        let over = |mut requests: BTreeMap<usize, Asked>, answers: Result<_, _>| {
            let request = requests.remove(&0).expect("it was asked");
            let (text, end) = request.over.expect("it is over once it is answered");
            Over {
                agent: request.agent,
                call: request.call,
                work,
                first_byte: request.first_byte,
                text,
                end,
                answers: answers.ok(),
            }
        };
        match open.purpose {
            Purpose::Check => self.checked(over(requests, answers)),
            Purpose::Point(target) if answers == Err(NoAnswer::Late) => {
                let call = &requests[&0].call;
                self.requests.unsaid(call.id);
                self.point_overdue(&call.reply_id, target);
            }
            Purpose::Point(target) => self.pointed(over(requests, answers), target),
            Purpose::Judge(question) => self.judged(over(requests, answers), *question),
            Purpose::Which { target, said } => {
                // The answers of the others settled it, or its time is up.
                for request in requests.values() {
                    let more = json!({"which": said});
                    self.cut(&request.call, Stream::BrokenOff, None, more);
                }
                self.which_answered(target, answers);
            }
            Purpose::Review(review) => self.review_settled(*review, requests, answers),
            Purpose::Member(question) => self.member_answered(*question, requests, answers),
            Purpose::TooLate => {
                let over = over(requests, answers);
                self.settle(&over.call, over.end, json!({}));
            }
        }
    }

    /// The request `call` of a question is over ([`Session::over`]). Its record says so when what
    /// it cost is not known, and so not counted.
    pub(in crate::session) fn settle(
        &mut self,
        call: &Call,
        end: Result<End, Error>,
        mut more: Value,
    ) {
        let cost = |usage: Option<Usage>| usage.and_then(|usage| usage.cost_usd);
        if matches!(end, Ok((_, _, usage)) if cost(usage).is_none()) {
            more["not_counted"] = json!(true);
        }
        self.over(call, end, more, |_, _| {});
    }

    /// The check `id` of the reply `check_of` comes too late, whatever it says: it is let run to
    /// its end for what it costs, or broken off.
    pub(super) fn check_is_late(&mut self, id: u64, check_of: &str, stream: Stream) {
        let open = self.asks.out.get_mut(&id).expect("its reply has it");
        open.purpose = Purpose::TooLate;
        let call = open.requests[&0].call.clone();
        if stream == Stream::BrokenOff {
            self.asks.out.remove(&id);
        }
        let more = json!({"check_of": check_of, "outcome": "too late"});
        self.cut(&call, stream, Some(CutReason::TooLate), more);
    }

    /// The questions to models, when work is broken off.
    pub(in crate::session) fn asks_break(&mut self, by: Break<'_>) {
        self.break_questions(|_, open| open.purpose.broken(by));
    }

    /// Breaks off the questions `which` names.
    pub(in crate::session) fn break_questions(&mut self, which: impl Fn(u64, &Open) -> bool) {
        let broken = self.asks.out.extract_if(.., |id, open| which(*id, open));
        for (_, open) in broken.collect::<Vec<_>>() {
            let note = open.purpose.note();
            if let Purpose::Member(question) = &open.purpose {
                self.question_over(question, open.requests);
                continue;
            }
            for request in open.requests.values() {
                match &note {
                    Some(note) => {
                        self.cut(&request.call, Stream::BrokenOff, None, note.clone());
                    }
                    None => self.requests.unsaid(request.call.id),
                }
            }
        }
    }
}

/// The answer to the first question, for the records; the requests' own have what each wrote.
pub(in crate::session) fn said(answers: &Result<Vec<Answer>, NoAnswer>) -> Value {
    let answer = match answers {
        Ok(answers) => &answers[0],
        Err(NoAnswer::Late) => return json!("late"),
        Err(NoAnswer::Failed(_)) => return json!("failed"),
    };
    let said = match &answer.said {
        Said::Chosen { choice, .. } => choice,
        Said::Is(Verdict::Unsure) => "unsure",
        _ => "no answer",
    };
    json!({"said": said, "sure": answer.sure, "why": answer.why})
}
