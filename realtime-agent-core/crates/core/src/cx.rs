//! What a step of a [`crate::hand::Hand`] or a [`crate::round::Round`] is answered with, and what
//! can be asked of the session from inside one.

pub(crate) mod info;

use std::pin::Pin;
use std::sync::Arc;

use bytes::Bytes;
use ra_model::{Request, Stop, Usage};
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::oneshot;

use crate::ability;
use crate::hand::{Check, Effect, Outcome, Permit, Place, Proposal, Sent};
use crate::member::{Inside, Query};
use crate::round::{Reply, View};

pub use info::Pieces;

pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// How a step is answered.
///
/// One left alone is [`Step::Base`]: the session does its own work there and then, with no copy,
/// no queue and no other task in between, so that what nobody rewrote costs nothing. One answered
/// later is a future that the session's own loop drives beside everything else: frames, the stop
/// key and the other members go on meanwhile. All of them run on that one loop, so two never run
/// at once; one that computes for long holds the session up and belongs on a thread of its own.
pub enum Step<T> {
    /// The base does it, as if nothing were rewritten.
    Base,
    Now(T),
    /// The session goes on meanwhile. Dropped, with the requests it has out, when what it is for
    /// is over.
    Later(BoxFuture<T>),
}

impl<T> Step<T> {
    pub fn later(future: impl Future<Output = T> + Send + 'static) -> Self {
        Step::Later(Box::pin(future))
    }
}

/// The number of a piece of work. It is another one from the moment new words of the user's are
/// taken, whether they start a task or change the one under way, and after a stop, a takeover, a
/// pause or the task's end: what was thought up under an old number is not sent any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Work(pub(crate) u64);

/// Why nothing was done, in words for the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub String);

/// The session, for one step of one member's round. Whatever is asked goes to the session's own
/// loop and is answered from there. A copy kept beyond its step is of no use: nobody answers.
#[derive(Debug, Clone)]
pub struct Cx {
    pub(crate) work: Option<Work>,
    /// The member's place in `members`.
    pub(crate) agent: usize,
    pub(crate) members: Arc<[String]>,
    /// The names of the step's own code, where they are not the session's.
    pub(crate) inside: Option<Arc<Inside>>,
    /// The step under way it is for.
    pub(crate) step: u64,
    /// The older screens, when somebody said how many it needs ([`crate::round::Round::keeps`]).
    pub(crate) older: Option<crate::session::Shared>,
    pub(crate) to: UnboundedSender<Ordered>,
}

/// An order, by the step it is from.
pub(crate) type Ordered = (u64, Order);

/// What a step asks for.
#[derive(Debug)]
pub(crate) enum Order {
    Find {
        a: Proposal<'static>,
        answer: oneshot::Sender<Result<Place<'static>, Refused>>,
    },
    Act {
        a: Proposal<'static>,
        at: Place<'static>,
        answer: oneshot::Sender<Outcome>,
    },
    Check {
        a: Proposal<'static>,
        at: Place<'static>,
        answer: oneshot::Sender<Check>,
    },
    Permit {
        a: Proposal<'static>,
        at: Place<'static>,
        answer: oneshot::Sender<Result<Permit, Refused>>,
    },
    Send {
        permit: Permit,
        answer: oneshot::Sender<Outcome>,
    },
    Effect {
        id: String,
        answer: oneshot::Sender<Effect>,
    },
    Ask {
        /// The member's own, without one.
        model: Option<String>,
        request: Request,
        /// Where each piece of the answer goes as it comes, for one who wants it so.
        pieces: Option<UnboundedSender<String>>,
        answer: oneshot::Sender<Result<Answer, NoAnswer>>,
    },
    /// A typed question, one, to the model of this name.
    Inquire {
        model: String,
        pictures: Vec<Bytes>,
        query: Query,
        answer: oneshot::Sender<Result<Vec<ability::Answer>, NoAnswer>>,
    },
    /// Nobody waits any more for the answer to one of those.
    Unwanted,
    /// Dropped once the task is over.
    Over(oneshot::Sender<()>),
    GiveHand {
        member: String,
        answer: oneshot::Sender<Result<(), Refused>>,
    },
    Fact(info::Fact),
    Say(String),
    Pause(String),
}

impl Order {
    /// Whether it is a question to a model.
    pub(crate) fn asks_a_model(&self) -> bool {
        matches!(self, Order::Ask { .. } | Order::Inquire { .. })
    }

    /// Whether anybody still waits for the answer.
    pub(crate) fn is_wanted(&self) -> bool {
        match self {
            Order::Ask { answer, .. } => !answer.is_closed(),
            Order::Inquire { answer, .. } => !answer.is_closed(),
            _ => true,
        }
    }
}

/// A model's answer to [`Cx::ask`].
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub text: String,
    /// Absent when the provider did not say.
    pub usage: Option<Usage>,
    /// Whether the model finished, or the reply was cut.
    pub stop: Stop,
}

/// Why there is none.
#[derive(Debug, Clone, PartialEq)]
pub enum NoAnswer {
    /// The session has no model of this name.
    NoModel(String),
    /// What it can cost at most is more than is left of the budget.
    Budget,
    Failed(ra_model::Error),
    /// The step it was for is over.
    Over,
}

const OVER: &str = "what it was for is over";

impl NoAnswer {
    /// As a request that failed.
    pub(crate) fn error(self) -> ra_model::Error {
        let why = match self {
            NoAnswer::Failed(error) => return error,
            NoAnswer::NoModel(name) => format!("the session has no model `{name}`"),
            NoAnswer::Budget => "it can cost more than is left of the budget".into(),
            NoAnswer::Over => OVER.into(),
        };
        ra_model::Error::new(ra_model::ErrorKind::Refused, why)
    }
}

impl Cx {
    /// The member whose round the step is of.
    pub fn who(&self) -> &str {
        let name = &self.members[self.agent];
        match &self.inside {
            Some(inside) => inside.within(name),
            None => name,
        }
    }

    /// `None` in a step for words the user is still saying.
    pub fn work(&self) -> Option<Work> {
        self.work
    }

    /// Puts an order and waits; `None` when the step it is from is over.
    async fn order<T>(&self, order: impl FnOnce(oneshot::Sender<T>) -> Order) -> Option<T> {
        let (answer, answered) = oneshot::channel();
        self.to.send((self.step, order(answer))).ok()?;
        answered.await.ok()
    }

    /// The whole reply of the member's own model to `view`. Its backup is not asked beside it.
    pub async fn base_decide(&self, view: &View<'_>) -> Result<Reply, NoAnswer> {
        let answer = self.asks(None, view.request().clone()).await?;
        Ok(Reply { text: answer.text })
    }

    /// Where the base finds the action to land. In [`crate::hand::Hand::find`] only.
    pub async fn base_find(&self, a: &Proposal<'_>) -> Result<Place<'static>, Refused> {
        let a = a.clone().into_owned();
        self.order(|answer| Order::Find { a, answer })
            .await
            .unwrap_or_else(|| Err(Refused(OVER.into())))
    }

    /// Carries the action out as the base does, asking the hand's `check`. In
    /// [`crate::hand::Hand::act`] only.
    pub async fn base_act(&self, a: &Proposal<'_>, at: &Place<'_>) -> Outcome {
        let (a, at) = (a.clone().into_owned(), at.clone().into_owned());
        self.order(|answer| Order::Act { a, at, answer })
            .await
            .unwrap_or_else(|| Err(Refused(OVER.into())))
    }

    /// What the reviewers the team is configured with say; `Go` when there are none. In
    /// [`crate::hand::Hand::check`] and [`crate::hand::Hand::act`] only.
    pub async fn base_check(&self, a: &Proposal<'_>, at: &Place<'_>) -> Check {
        let (a, at) = (a.clone().into_owned(), at.clone().into_owned());
        self.order(|answer| Order::Check { a, at, answer })
            .await
            .unwrap_or_else(|| Check::No(OVER.into()))
    }

    /// Leave to send this action at this place, once. In [`crate::hand::Hand::act`] only.
    pub async fn permit(&self, a: &Proposal<'_>, at: &Place<'_>) -> Result<Permit, Refused> {
        let (a, at) = (a.clone().into_owned(), at.clone().into_owned());
        self.order(|answer| Order::Permit { a, at, answer })
            .await
            .unwrap_or_else(|| Err(Refused(OVER.into())))
    }

    /// Sends the action of `permit` to the gate.
    pub async fn send(&self, permit: Permit) -> Outcome {
        self.order(|answer| Order::Send { permit, answer })
            .await
            .unwrap_or_else(|| Err(Refused(OVER.into())))
    }

    /// What is different on the screen after an action sent from this step, once that is known.
    pub async fn effect(&self, sent: &Sent<'_>) -> Effect {
        let id = sent.id().to_string();
        self.order(|answer| Order::Effect { id, answer })
            .await
            .unwrap_or_else(|| Effect {
                changed: false,
                text: OVER.into(),
            })
    }

    /// Gives the right to act to `member`, at once, whoever has it: the reply of the one that had it is
    /// read no further, its permits are void, and the gate drops what of its is not carried out
    /// and lets go of what it holds down. `member` is asked anew, as the one that acts, on the
    /// newest frame. A step of either's round is over with it. Refused for one that may not act.
    pub async fn let_act(&self, member: &str) -> Result<(), Refused> {
        let member = member.to_string();
        self.order(|answer| Order::GiveHand { member, answer })
            .await
            .unwrap_or_else(|| Err(Refused(OVER.into())))
    }

    /// Asks the session's model `model`. The most it can cost is set aside of the budget first;
    /// dropping this breaks the request off.
    pub async fn ask(&self, model: &str, request: Request) -> Result<Answer, NoAnswer> {
        self.asks(Some(model.to_string()), request).await
    }

    /// The same of the model of the member itself, or of its backup while that stands in.
    pub(crate) async fn ask_own(&self, request: Request) -> Result<Answer, NoAnswer> {
        self.asks(None, request).await
    }

    async fn asks(&self, model: Option<String>, request: Request) -> Result<Answer, NoAnswer> {
        self.order(|answer| Order::Ask {
            model,
            request,
            pieces: None,
            answer,
        })
        .await
        .unwrap_or(Err(NoAnswer::Over))
    }

    /// Shows the user a line of its own.
    pub fn say(&self, text: impl Into<String>) {
        // The session is gone only when it is ending.
        let _ = self.to.send((self.step, Order::Say(text.into())));
    }

    /// The code of this step failed, as `text` tells the user: the task is paused until they say
    /// that it goes on. The step is over with it, whatever it answers.
    pub fn pause(&self, text: impl Into<String>) {
        let _ = self.to.send((self.step, Order::Pause(text.into())));
    }
}
