//! What a round that thinks may ask the session about the screen and the task meanwhile.

use bytes::Bytes;
use ra_model::{Request, Stop};
use ra_protocol::Rect;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::sync::oneshot;

use super::{Cx, NoAnswer, OVER, Order, Refused};
use crate::ability::Answer;
use crate::member::Query;
use crate::round::{AskedAs, Changed, KeptPolicy, Line, Means, Past, Screen, Stepped, Tool};
use crate::study::Recorded;

/// A question of that kind. Whoever serves it is `session/members/info.rs`.
#[derive(Debug)]
pub(crate) enum Fact {
    Look(oneshot::Sender<Screen>),
    Newest(oneshot::Sender<Screen>),
    Changed(oneshot::Sender<Screen>),
    Steps(oneshot::Sender<Vec<Stepped>>),
    Settled(oneshot::Sender<Vec<Stepped>>),
    Zoom(Rect, oneshot::Sender<Result<Bytes, Refused>>),
    Means(Line, oneshot::Sender<Option<Means>>),
    AskedAs(String, Changed, oneshot::Sender<Result<AskedAs, NoAnswer>>),
    PolicySaid(oneshot::Sender<()>),
    PolicyDue(oneshot::Sender<()>),
    PolicyRecorded(oneshot::Sender<Option<Recorded>>),
    PolicyWriting(oneshot::Sender<String>),
    Tools(oneshot::Sender<Vec<Tool>>),
    Tool(String, oneshot::Sender<Option<String>>),
    KeptPolicies(oneshot::Sender<Vec<KeptPolicy>>),
}

impl Cx {
    async fn fact<T>(&self, fact: impl FnOnce(oneshot::Sender<T>) -> Fact) -> Option<T> {
        self.order(|answer| Order::Fact(fact(answer))).await
    }

    /// The same for what has no answer once the round is over: whoever asks is dropped with it.
    async fn known<T>(&self, fact: impl FnOnce(oneshot::Sender<T>) -> Fact) -> T {
        match self.fact(fact).await {
            Some(known) => known,
            None => std::future::pending().await,
        }
    }

    /// The newest screen. The lines given after [`crate::round::Given::Look`] with its frame are
    /// meant for it.
    pub async fn look(&self) -> Screen {
        self.known(Fact::Look).await
    }

    /// The newest screen, and the lines go on being meant for the one they were: to judge whether a
    /// plan is out of date, and for one that looks on.
    pub async fn newest(&self) -> Screen {
        self.known(Fact::Newest).await
    }

    /// The newest screen, once it is another than the one the round looks at: the one it was given
    /// with its facts, or by [`Cx::look`] or this since. A change while it did something else is
    /// not waited for again.
    pub async fn changed(&self) -> Screen {
        self.known(Fact::Changed).await
    }

    /// Every step so far, with what came of each as far as it is known.
    pub async fn steps(&self) -> Vec<Stepped> {
        self.known(Fact::Steps).await
    }

    /// The same, once it is known of all.
    pub async fn settled(&self) -> Vec<Stepped> {
        self.known(Fact::Settled).await
    }

    /// A close-up of this part of the newest screen, given in its pixels: a JPEG at the screen's
    /// full resolution.
    pub async fn zoom(&self, part: Rect) -> Result<Bytes, Refused> {
        let asked = self.fact(|answer| Fact::Zoom(part, answer)).await;
        asked.unwrap_or_else(|| Err(Refused(OVER.into())))
    }

    /// The task's key screens before the one the round looks at, the oldest first: as many of the
    /// last ones as it said it needs ([`crate::round::Round::keeps`]).
    pub fn screens(&self) -> Vec<Past> {
        crate::session::older(self.older.as_ref(), self.agent)
    }

    /// What this line says, as it would be read on the screen it is meant for: nothing is sent, and
    /// no model is asked. None for one that is no action, or cannot be read.
    pub async fn means(&self, line: &Line) -> Option<Means> {
        let line = line.clone();
        self.known(|answer| Fact::Means(line, answer)).await
    }

    /// What our own agent would be asked now if its model were `model`, and with `changed` in the
    /// place of the facts there are. For [`crate::round::Round::think`] alone: another step has no
    /// answer.
    pub async fn asked_as(&self, model: &str, changed: &Changed) -> Result<AskedAs, NoAnswer> {
        let (model, changed) = (model.to_string(), changed.clone());
        let asked = self.fact(|answer| Fact::AskedAs(model, changed, answer));
        let asked = asked.await;
        asked.unwrap_or(Err(NoAnswer::Over))
    }

    /// Returns once the policy it gave has something new for it: it said something, began to fail, or
    /// ended, since this round began. At once when none runs.
    pub async fn policy_said(&self) {
        self.known(Fact::PolicySaid).await
    }

    /// Returns once the policy it gave is to be looked at again: while it has not said that a round of
    /// its task is over at once; then when a round ended that it may be judged by, and a change has played as many as that
    /// takes ([`ra_policy::Engine::is_due`]). Sooner when it does nothing, is held or over, or the last
    /// change did not go in.
    pub async fn policy_due(&self) {
        self.known(Fact::PolicyDue).await
    }

    /// What the policy it gave has seen and done since it began, to look at again and to try code over.
    /// `None` before there is one, and where nothing is recorded (`session.policy.recorded_mb`).
    pub async fn policy_recorded(&self) -> Option<Recorded> {
        self.known(Fact::PolicyRecorded).await
    }

    /// How a policy is written, for the model that is to: the text of the configuration, with the
    /// list of tools in it.
    pub async fn policy_writing(&self) -> String {
        self.known(Fact::PolicyWriting).await
    }

    /// The tools a policy may call: those that come with the engine, then those that models wrote,
    /// the newest first.
    pub async fn tools(&self) -> Vec<Tool> {
        self.known(Fact::Tools).await
    }

    /// The policies of earlier times that are kept, the newest first; at most ten. Each may be given
    /// by its place in this list ([`crate::round::Policy::Take`]).
    pub async fn kept_policies(&self) -> Vec<KeptPolicy> {
        self.known(Fact::KeptPolicies).await
    }

    /// The source of a tool; or of one of [`Cx::kept_policies`], by its number from 1.
    pub async fn tool(&self, name: &str) -> Option<String> {
        self.known(|answer| Fact::Tool(name.into(), answer)).await
    }

    /// Returns once the user's task is over, which is after many rounds.
    pub async fn over(&self) {
        self.order(Order::Over).await;
    }

    /// Asks the session's model `model` as [`Cx::ask`] does, and gives its answer as it comes. Asked
    /// in this round, it may be waited for longer: until the task is over.
    pub fn pieces(&self, model: &str, request: Request) -> Pieces {
        let (to, pieces) = unbounded_channel();
        let (answer, over) = oneshot::channel();
        // It is gone only when the session is ending: then `over` has no answer either.
        let _ = self.to.send((
            self.step,
            Order::Ask {
                model: Some(model.into()),
                request,
                pieces: Some(to),
                answer,
            },
        ));
        Pieces {
            pieces,
            over: Some(over),
            stop: Stop::Complete,
        }
    }

    /// Asks the session's model `model` for a yes or a no, or which of several, about these
    /// pictures. A decision model is asked as one. It may be waited for as [`Cx::pieces`].
    pub async fn inquire(
        &self,
        model: &str,
        pictures: Vec<Bytes>,
        query: Query,
    ) -> Result<Answer, NoAnswer> {
        let model = model.to_string();
        let mut waits = Waits(Some(self));
        let answer = self.order(|answer| Order::Inquire {
            model,
            pictures,
            query,
            answer,
        });
        let answers = answer.await.unwrap_or(Err(NoAnswer::Over));
        waits.0 = None;
        Ok(answers?.into_iter().next().expect("one to each question"))
    }
}

/// Dropped before its answer came, a question is broken off.
struct Waits<'a>(Option<&'a Cx>);

impl Drop for Waits<'_> {
    fn drop(&mut self) {
        if let Some(cx) = self.0 {
            let _ = cx.to.send((cx.step, Order::Unwanted));
        }
    }
}

/// An answer as it comes. Dropped, the request is broken off.
pub struct Pieces {
    pieces: UnboundedReceiver<String>,
    /// How it ended; none once that was given.
    over: Option<oneshot::Receiver<Result<super::Answer, NoAnswer>>>,
    stop: Stop,
}

impl Pieces {
    /// The next piece; none once it is all there. An error is the last.
    pub async fn next(&mut self) -> Option<Result<String, NoAnswer>> {
        if let Some(piece) = self.pieces.recv().await {
            return Some(Ok(piece));
        }
        let over = self.over.take()?.await;
        match over.unwrap_or(Err(NoAnswer::Over)) {
            Ok(answer) => {
                self.stop = answer.stop;
                None
            }
            Err(none) => Some(Err(none)),
        }
    }

    /// How it ended, once it is all there: a model that was cut had more to say.
    pub fn stop(&self) -> Stop {
        self.stop
    }
}
