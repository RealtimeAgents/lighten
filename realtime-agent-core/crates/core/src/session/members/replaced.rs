//! The session's side of the steps a [`Hand`] or a [`Round`] rewrites: asking for one, driving what
//! is answered later, and serving what is asked for meanwhile.
//!
//! The futures of the steps are polled here, in the session's own loop and after the shell's
//! messages: a stop is taken first, and drops them. What a step asks for comes back as an order
//! ([`Order`]), which is served at once or, when it is about a line, by whoever reads that line
//! (`act.rs`).

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use futures_util::{StreamExt, stream};
use ra_commands::Space;
use ra_model::{Error, ErrorKind, Event, Model, Part, Prices, Request, Stop};
use ra_words::say;
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;
use tokio::time::Instant;

use super::info;
use super::think::Thinking;
use super::written::Question;
use crate::ability::{self, Typed};
use crate::config::Config;
use crate::cx::info::Fact;
use crate::cx::{Answer, BoxFuture, Cx, NoAnswer, Order, Ordered, Refused, Step, Work};
use crate::hand::{Check, Effect, Hand, HandLimits, Outcome, Parts, Place};
use crate::look::{Asked as Looks, Look, Shown};
use crate::progress::{self, CutReason, RequestKind, RightMoved};
use crate::prompt::Controls;
use crate::round::{Given, Reply, Round, RoundLimits, View};
use crate::session::action::act::Which;
use crate::session::action::alone::Client;
use crate::session::checks::asks::Purpose;
use crate::session::request::requests::{Making, Owner, Reading, Stream};
use crate::session::task::breaks::Break;
use crate::session::{Call, Cut, End, Hedge, Run, Session, TaskState, Timer, unended};
use crate::{NotPlaced, Placed};

/// What a picture is counted as before its request is made: a token for every 16x16 pixels of a
/// frame at its largest, 1568 a side (`capture.max_image`).
const PICTURE_TOKENS: usize = 98 * 98;

pub(in crate::session) struct Replaced {
    /// What each agent works with, in the order of the session's agents.
    with: Vec<With>,
    /// Whether any of it is not the base's.
    any: bool,
    /// The session's models, by the names a step asks them by.
    pub(super) models: HashMap<String, Arc<dyn Model>>,
    /// As the next step is given it.
    pub(in crate::session) cx: Cx,
    orders: UnboundedReceiver<Ordered>,
    under_way: Vec<UnderWay>,
    /// The rounds that teams think up (`think.rs`)...
    pub(in crate::session) thinking: Vec<Thinking>,
    /// ...by which number each asks in the task under way, in its rounds and beside them...
    pub(super) asks_as: Vec<(u64, usize)>,
    /// ...and what they ask while the task is paused.
    pub(in crate::session) held: Vec<Ordered>,
    asked: Vec<Asked>,
    /// Whoever waits for the end of the task.
    until_over: Vec<oneshot::Sender<()>>,
    /// How many lines with an action there were.
    lines: u64,
}

/// What an agent works with; without a hand or a round, the base's.
pub(in crate::session) struct With {
    pub(in crate::session) hand: Option<Arc<dyn Hand>>,
    pub(in crate::session) hand_limits: HandLimits,
    round: Option<Arc<dyn Round>>,
    round_limits: RoundLimits,
}

impl With {
    /// The hand, for one of its steps.
    pub(in crate::session) fn a_hand(&self) -> Arc<dyn Hand> {
        self.hand
            .clone()
            .expect("it is asked only where there is one")
    }

    pub(super) fn a_round(&self) -> Arc<dyn Round> {
        self.round
            .clone()
            .expect("it is asked only where there is one")
    }
}

/// A step answered later.
struct UnderWay {
    step: u64,
    agent: usize,
    of: Of,
    began: Instant,
    future: BoxFuture<Came>,
}

/// What a step is about.
pub(in crate::session) enum Of {
    /// The line at the head of the reply to this request.
    Line {
        run: u64,
        reply_id: String,
        which: Which,
    },
    /// A request, whose reader waits for the stream.
    Round(Box<Unmade>),
    /// An action that ran.
    Action(String),
    /// An action of a client's outside the shell, with where it lands.
    Client(Box<(Client, Placed)>),
    /// The task, for a team that thinks up its steps (`think.rs`).
    Team,
    /// A look of the team's own, by its number and its word (`screen/looks.rs`).
    Look(u64, String),
}

pub(in crate::session) struct Unmade {
    run: u64,
    to: oneshot::Sender<ra_model::Reply>,
    /// The request as the base would make it, until it is said what it shows.
    base: Option<Base<'static>>,
}

/// A request before the member's round has seen it.
struct Base<'a> {
    view: View<'a>,
    /// Its model is the backup, in place of the member's own.
    stands_in: bool,
}

/// A request on its way: its reply, how the points in it are read, and what may go out beside it.
struct Going {
    reply: ra_model::Reply,
    space: Space,
    hedge: Option<Hedge>,
    /// The member's own round replies: what it asks a model for is a request of its own, and this
    /// one is not made.
    own_reply: bool,
    /// What was said of it at once.
    said: Vec<Said>,
}

impl Going {
    /// The request as it is shown, to the model it is for.
    fn of(view: View<'_>) -> Self {
        Self {
            space: view.own.space,
            reply: view.own.model.stream(view.own.request),
            hedge: view.backup,
            own_reply: false,
            said: Vec::new(),
        }
    }
}

/// What came of sending a request: its reply, as far as it is known where that comes from, and the
/// rest as in [`Going`].
pub(in crate::session) struct Sent {
    pub(in crate::session) reply: ra_model::Reply,
    pub(in crate::session) space: Space,
    pub(in crate::session) own_reply: bool,
}

/// A step's name, and what was said there; `None` when its time was over.
type Said = (&'static str, Option<Value>);

/// What a step came to; `None` when its time was over.
pub(in crate::session) enum Came {
    See(Option<View<'static>>),
    Decide(Option<Result<Reply, NoAnswer>>),
    Find(Option<Result<Place<'static>, Refused>>),
    Act(Option<Outcome>),
    Check(Option<Check>),
    Verify(Option<Effect>),
    Look(Option<Result<Shown, Refused>>),
}

/// What there is to do for the steps under way.
pub(in crate::session) enum Happened {
    Ordered(Ordered),
    Came(Came, usize, Of, Instant),
    /// Something, or its end, comes of the round of this agent for its request of this number.
    Given(usize, u64, Option<Result<Given, NoAnswer>>),
    /// Nobody waits for the answer to this request any more.
    Unwanted(u64),
}

/// A request made with [`Cx::ask`].
struct Asked {
    /// Whose step asked it.
    by: String,
    call: Call,
    text: String,
    /// Where it goes as it comes too, when it is wanted so.
    pieces: Option<UnboundedSender<String>>,
    answer: oneshot::Sender<Result<Answer, NoAnswer>>,
}

/// What becomes of a step that was just asked for.
pub(in crate::session) enum Begun<T> {
    Base,
    Now(T),
    /// To be driven ([`Replaced::drive`]).
    Later(BoxFuture<Came>),
}

impl Of {
    fn run(&self) -> Option<u64> {
        match self {
            Of::Line { run, .. } => Some(*run),
            Of::Round(round) => Some(round.run),
            Of::Action(_) | Of::Client(_) | Of::Team | Of::Look(..) => None,
        }
    }
}

impl Replaced {
    /// An error says which of `parts` are nobody's.
    pub(in crate::session) fn new(
        mut parts: Parts,
        config: &Config,
        models: HashMap<String, Arc<dyn Model>>,
    ) -> Result<Self, String> {
        let (to, orders) = unbounded_channel();
        let members = config.agents.iter().map(|agent| agent.name.clone());
        let with: Vec<With> = (config.agents.iter())
            .map(|agent| {
                let own = parts.members.remove(&agent.name).unwrap_or_default();
                let hand = own.hand.or_else(|| parts.hand.clone());
                let round = own.round;
                With {
                    hand_limits: hand.as_ref().map(|hand| hand.limits()).unwrap_or_default(),
                    hand,
                    round_limits: (round.as_ref())
                        .map(|round| round.limits())
                        .unwrap_or_default(),
                    round,
                }
            })
            .collect();
        if let Some(name) = parts.members.into_keys().next() {
            return Err(format!(
                "a hand or a round is given to `{name}`, which is not one of the session's agents"
            ));
        }
        let rounds = with.iter().map(|with| with.round.as_ref());
        let looks = parts.looks.iter().map(|look| look.keeps());
        let older = info::Older::new(rounds, looks.max().unwrap_or(0), config.older_screens_mb);
        Ok(Self {
            any: config.policy.is_some()
                || !parts.looks.is_empty()
                || (with.iter()).any(|with| with.hand.is_some() || with.round.is_some()),
            with,
            models,
            cx: Cx {
                work: None,
                agent: 0,
                members: members.collect(),
                inside: None,
                step: 0,
                older,
                to,
            },
            orders,
            under_way: Vec::new(),
            thinking: Vec::new(),
            asks_as: Vec::new(),
            held: Vec::new(),
            asked: Vec::new(),
            until_over: Vec::new(),
            lines: 0,
        })
    }

    /// The session's model of this name.
    pub(in crate::session) fn model(&self, name: &str) -> Option<&Arc<dyn Model>> {
        self.models.get(name)
    }

    /// The older screens, when one of the rounds needs any.
    pub(in crate::session) fn older(&self) -> Option<&info::Shared> {
        self.cx.older.as_ref()
    }

    /// What agent `i` works with.
    pub(in crate::session) fn with(&self, i: usize) -> &With {
        &self.with[i]
    }

    /// Puts `round` in the place of agent `i`'s, whose own it returns. What that asked is nobody's any
    /// more.
    pub(in crate::session) fn puts_in(
        &mut self,
        i: usize,
        round: Option<Arc<dyn Round>>,
    ) -> Option<Arc<dyn Round>> {
        self.asks_as.retain(|(_, agent)| *agent != i);
        std::mem::replace(&mut self.with[i].round, round)
    }

    /// Whose the step about `of` is, of agent `i`'s.
    fn whose(&self, i: usize, of: &Of) -> String {
        match of {
            Of::Round(_) | Of::Team => self.with[i].a_round().name().to_string(),
            Of::Line { .. } | Of::Action(_) | Of::Client(_) => {
                self.with[i].a_hand().name().to_string()
            }
            Of::Look(_, word) => word.clone(),
        }
    }

    /// Whether there is anything to wait for ([`Replaced::next`]).
    pub(in crate::session) fn busy(&self) -> bool {
        self.any
            && (!self.under_way.is_empty()
                || !self.asked.is_empty()
                || !self.orders.is_empty()
                || self.waits_for_steps())
    }

    /// Goes on with the steps under way until one of them needs the session. Nothing is lost when
    /// it is dropped before.
    pub(in crate::session) async fn next(&mut self) -> Happened {
        std::future::poll_fn(|cx| self.poll(cx)).await
    }

    fn poll(&mut self, cx: &mut Context<'_>) -> Poll<Happened> {
        if let Poll::Ready(Some(order)) = self.orders.poll_recv(cx) {
            return Poll::Ready(Happened::Ordered(order));
        }
        let mut k = 0;
        while let Some(on) = self.under_way.get_mut(k) {
            // Its request was cancelled.
            if let Of::Round(round) = &mut on.of
                && round.to.poll_closed(cx).is_ready()
            {
                self.under_way.remove(k);
                continue;
            }
            if let Poll::Ready(came) = on.future.as_mut().poll(cx) {
                let on = self.under_way.remove(k);
                return Poll::Ready(Happened::Came(came, on.agent, on.of, on.began));
            }
            k += 1;
        }
        if let Poll::Ready(given) = self.poll_steps(cx) {
            return Poll::Ready(given);
        }
        for asked in &mut self.asked {
            if asked.answer.poll_closed(cx).is_ready() {
                return Poll::Ready(Happened::Unwanted(asked.call.id));
            }
        }
        // What the steps have just asked for.
        match self.orders.poll_recv(cx) {
            Poll::Ready(Some(order)) => Poll::Ready(Happened::Ordered(order)),
            _ => Poll::Pending,
        }
    }

    /// Asks for a step of agent `agent`'s. `came` says which step it is.
    pub(in crate::session) fn begin<T: Send + 'static>(
        &mut self,
        agent: usize,
        work: Option<Work>,
        limit: Duration,
        came: fn(Option<T>) -> Came,
        ask: impl FnOnce(&With, &Cx) -> Step<T>,
    ) -> Begun<T> {
        self.cx.step += 1;
        self.cx.agent = agent;
        self.cx.work = work;
        match ask(&self.with[agent], &self.cx) {
            Step::Base => Begun::Base,
            Step::Now(this) => Begun::Now(this),
            Step::Later(future) => Begun::Later(Box::pin(async move {
                came(tokio::time::timeout(limit, future).await.ok())
            })),
        }
    }

    /// Goes on with the step that was asked for last, beside everything else.
    pub(in crate::session) fn drive(&mut self, of: Of, future: BoxFuture<Came>) {
        self.under_way.push(UnderWay {
            step: self.cx.step,
            agent: self.cx.agent,
            of,
            began: Instant::now(),
            future,
        });
    }

    /// Has `look` look for agent `agent`, beside everything else.
    pub(in crate::session) fn looks(
        &mut self,
        agent: usize,
        (id, look): (u64, Arc<dyn Look>),
        work: Work,
        asked: Looks,
    ) {
        self.cx.step += 1;
        (self.cx.agent, self.cx.work) = (agent, Some(work));
        let (word, limit) = (look.word().to_string(), look.within());
        let shown = look.look(self.cx.clone(), asked);
        let future = async move { Came::Look(tokio::time::timeout(limit, shown).await.ok()) };
        self.drive(Of::Look(id, word), Box::pin(future));
    }

    /// Goes on only with the looks that are `wanted` by their numbers.
    pub(in crate::session) fn only_looks(&mut self, wanted: impl Fn(u64) -> bool) {
        self.under_way
            .retain(|on| !matches!(on.of, Of::Look(id, _) if !wanted(id)));
    }

    /// The number of a line whose action is about to be found.
    pub(in crate::session) fn next_line(&mut self) -> u64 {
        self.lines += 1;
        self.lines
    }

    /// The steps of the line being read in the reply to request `run` go no further. What they
    /// had asked is broken off with them.
    pub(in crate::session) fn forget_line(&mut self, run: u64) {
        self.under_way
            .retain(|on| !matches!(on.of, Of::Line { run: of, .. } if of == run));
    }

    /// The same for all the steps of that reply; whether its request was still to be made.
    pub(in crate::session) fn forget(&mut self, run: u64) -> bool {
        self.forget_line(run);
        let before = self.under_way.len() + self.thinking.len();
        self.under_way.retain(|on| on.of.run() != Some(run));
        self.thinking.retain(|one| !one.is(run));
        self.under_way.len() + self.thinking.len() < before
    }

    /// The work under way is over, or another one from now on. Returns the actions still to be
    /// judged. A request lives as long as its reply, which may be one to the new words, and a look as
    /// long as somebody waits for it.
    fn void(&mut self) -> Vec<String> {
        let mut left = Vec::new();
        let over = |on: &mut UnderWay| !matches!(on.of, Of::Round(_) | Of::Look(..));
        for on in self.under_way.extract_if(.., over) {
            match on.of {
                Of::Action(id) => left.push(id),
                Of::Client(asked) => {
                    let _ = asked.0.answer.send(Err(NotPlaced::Outlived));
                }
                Of::Line { .. } | Of::Round(_) | Of::Team | Of::Look(..) => {}
            }
        }
        left
    }

    /// The request `run`, once the member's round has said what it shows and whether a model is
    /// asked at all.
    fn round(&mut self, agent: usize, run: u64, base: Base<'_>) -> Going {
        if self.with[agent].round.is_none() {
            return Going::of(base.view);
        }
        let (work, limit) = (base.view.work, self.with[agent].round_limits.see);
        let begun = self.begin(agent, work, limit, Came::See, |with, cx| {
            with.a_round().see(cx, &base.view)
        });
        let mut said = Vec::new();
        let view = match begun {
            Begun::Base => base.view,
            Begun::Now(seen) => {
                let seen = Came::See(Some(seen));
                said.push(seen.words());
                let Came::See(Some(seen)) = seen else {
                    unreachable!("made just now")
                };
                seen
            }
            Begun::Later(future) => {
                let base = Base {
                    view: base.view.into_owned(),
                    stands_in: base.stands_in,
                };
                return self.wait_for(run, base.view.own.space, Some(base), future);
            }
        };
        let stands_in = base.stands_in;
        let mut going = self.answer(agent, run, Base { view, stands_in });
        going.said.splice(0..0, said);
        going
    }

    fn answer(&mut self, agent: usize, run: u64, base: Base<'_>) -> Going {
        let Base { view, stands_in } = base;
        let space = view.own.space;
        if !stands_in {
            let (work, limit) = (view.work, self.with[agent].round_limits.decide);
            let begun = self.begin(agent, work, limit, Came::Decide, |with, cx| {
                with.a_round().decide(cx, &view)
            });
            match begun {
                Begun::Base => {}
                Begun::Now(reply) => {
                    return Going {
                        said: vec![Came::Decide(Some(reply.clone())).words()],
                        reply: whole(reply),
                        space,
                        hedge: None,
                        own_reply: true,
                    };
                }
                Begun::Later(future) => return self.wait_for(run, space, None, future),
            }
        }
        Going::of(view)
    }

    /// Goes on with a step the request `run` waits for.
    fn wait_for(
        &mut self,
        run: u64,
        space: Space,
        base: Option<Base<'static>>,
        future: BoxFuture<Came>,
    ) -> Going {
        let (to, given) = oneshot::channel::<ra_model::Reply>();
        let own_reply = base.is_none();
        self.drive(Of::Round(Box::new(Unmade { run, to, base })), future);
        // Dropped without a reply, it ends with nothing in it.
        let given = stream::once(given).filter_map(|given| std::future::ready(given.ok()));
        Going {
            reply: Box::pin(given.flatten()),
            space,
            hedge: None,
            own_reply,
            said: Vec::new(),
        }
    }
}

/// Reads the answer in a reply that was cut only where more comes after it: otherwise what was cut may
/// be of the answer.
fn as_far_as_whole(read: ability::Read) -> ability::Read {
    Arc::new(move |text, stop| {
        let answer = read(text, stop);
        match stop != Stop::Complete && answer.why.is_empty() {
            true => ability::Answer::new(ability::Said::Nothing, "the answer was cut"),
            false => answer,
        }
    })
}

/// A reply that is there in one piece, as a stream.
fn whole(reply: Result<Reply, NoAnswer>) -> ra_model::Reply {
    let at = Instant::now();
    match reply {
        Ok(Reply { text }) => Box::pin(stream::iter([
            Ok(Event::Sent { at }),
            Ok(Event::FirstByte { at }),
            Ok(Event::Text { delta: text, at }),
            Ok(Event::End {
                at,
                stop: Stop::Complete,
                usage: None,
            }),
        ])),
        Err(none) => Box::pin(stream::iter([Err(none.error())])),
    }
}

/// The most a request can cost: a token is a byte of text at least.
pub(in crate::session) fn most_usd(prices: Prices, request: &Request) -> f64 {
    let parts = request.turns.iter().flat_map(|turn| &turn.parts);
    let input: usize = parts
        .map(|part| match part {
            Part::Text(text) => text.len(),
            Part::Jpeg(_) => PICTURE_TOKENS,
        })
        .sum();
    let input = (request.system.len() + input) as f64;
    (input * prices.input + f64::from(request.max_output_tokens) * prices.output) / 1e6
}

impl Session {
    /// What was thought up for the work under way, when work is broken off: proposals and their
    /// reviews, the steps.
    pub(in crate::session) fn work_break(&mut self, by: Break<'_>) {
        match by {
            Break::Words | Break::Begins | Break::Pause => self.new_work(),
            Break::Stop { .. } => {
                self.new_work();
                self.agents_looks_end();
            }
            // With what a round had asked that was still waited for.
            Break::Ended => {
                self.new_work();
                self.agents_looks_end();
                self.replaced.no_task();
                self.facts.no_task();
                if self.live_mode.is_on() {
                    self.older_anew();
                }
                let asked = self.replaced.asked.iter().map(|asked| asked.call.id);
                for id in asked.collect::<Vec<_>>() {
                    self.ask_unwanted(id);
                }
                self.unwanted(Question::is_of_a_step);
                self.replaced.until_over.clear();
            }
            // With the steps of the replies too.
            Break::Left => {
                self.new_work();
                self.replaced.under_way.clear();
                self.replaced.thinking.clear();
                self.replaced.no_task();
                self.drop_unwanted();
            }
            // It is void by then, or will be with the end that follows.
            Break::Heard { .. } | Break::Told | Break::Halt | Break::Ends => {}
        }
    }

    /// The work from now on is another: what was thought up for the one before is not carried out any
    /// more. By itself for an agent of a team that is taken its work, and for words that begin a task.
    pub(in crate::session) fn new_work(&mut self) {
        self.desk.reset();
        self.break_questions(|_, open| matches!(open.purpose, Purpose::Review(_)));
        self.work = self.works.next();
        for id in self.replaced.void() {
            self.hand_looked(&id, None);
        }
        self.drop_unwanted();
    }

    /// Breaks off the questions nobody waits for any more.
    fn drop_unwanted(&mut self) {
        let unwanted = self.replaced.asked.iter().filter(|a| a.answer.is_closed());
        for id in unwanted.map(|asked| asked.call.id).collect::<Vec<_>>() {
            self.ask_unwanted(id);
        }
    }

    /// Sends the request `run` of agent `i` by the steps of its round. `own` is the request, to the
    /// backup model when that `stands_in`; `hedge` is left with what may go out beside it. `guess`:
    /// it is made on words the user is still saying.
    pub(in crate::session) fn send_request(
        &mut self,
        (i, run): (usize, u64),
        own: Hedge,
        hedge: &mut Option<Hedge>,
        stands_in: bool,
        guess: bool,
    ) -> Sent {
        let frame = self.world.frame.as_ref().expect("the caller saw a frame");
        let Controls {
            numbered,
            truncated,
            near,
        } = self.controls();
        // Named by its field, so that the step can be asked for while they are lent.
        let numbered = match numbered.is_empty() {
            true => &[],
            false => self.world.numbers.known(),
        };
        let view = View {
            work: (!guess).then_some(self.work),
            who: Cow::Borrowed(&self.agents[i].config.name),
            acts: guess || self.acts_now(i),
            frame: frame.meta.frame_id,
            image: frame.meta.geometry.image,
            pointer: frame.meta.pointer,
            controls: Cow::Borrowed(numbered),
            truncated,
            near,
            own,
            backup: hedge.take(),
        };
        let going = self.replaced.round(i, run, Base { view, stands_in });
        *hedge = going.hedge;
        for said in going.said {
            self.note_said(said, i, ("reply_id", &format!("r{run}")), None);
        }
        Sent {
            reply: going.reply,
            space: going.space,
            own_reply: going.own_reply,
        }
    }

    /// Something of the steps under way needs the session.
    pub(in crate::session) fn on_replaced(&mut self, happened: Happened) {
        match happened {
            Happened::Ordered((step, order)) => self.on_order(step, order),
            Happened::Came(came, agent, of, began) => self.on_came(came, agent, of, began),
            Happened::Given(agent, run, given) => self.on_given(agent, run, given),
            Happened::Unwanted(id) => self.ask_unwanted(id),
        }
    }

    /// The reply to agent `i`'s request `id`, while it is read.
    fn reading(&mut self, i: usize, id: u64) -> Option<&mut Run> {
        if self.is_live(i) {
            return self.live_mode.reading(id);
        }
        let waits = self.members.guess.as_mut().map(|(guess, ..)| guess);
        let guesses = self.speculation.iter_mut().chain(waits);
        let run = self.agents[i].mind.run.as_mut();
        let runs = run.into_iter().chain(guesses.map(|guess| &mut guess.run));
        runs.into_iter().find(|run| run.call.id == id)
    }

    /// The step `step` asks for something. Its answer is dropped unsaid when the step is over, or
    /// is none that may ask for this.
    pub(super) fn on_order(&mut self, step: u64, order: Order) {
        if self.replaced.team(step).is_some() && self.holds_question(&order) {
            return self.replaced.held.push((step, order));
        }
        // Its task may just have ended with that.
        let team = self.replaced.team(step);
        let on = self.replaced.under_way.iter().find(|on| on.step == step);
        let from = on.map(|on| (on.agent, &on.of));
        let from = from.or(team.map(|agent| (agent, &Of::Team)));
        let whose = |(agent, of)| self.replaced.whose(agent, of);
        let by = from.map(whose).unwrap_or_default();
        match (order, from) {
            (Order::Say(text), _) => self.notice(text.into()),
            (Order::Pause(text), _) => self.breaks(text.into()),
            (Order::Fact(Fact::AskedAs(.., answer)), _) if team.is_none() => {
                let why = "only a round that thinks can ask what our own agent would be asked";
                let error = Error::new(ErrorKind::Refused, why);
                let _ = answer.send(Err(NoAnswer::Failed(error)));
            }
            (Order::Fact(fact), Some((agent, _))) => self.on_fact(agent, fact),
            (
                Order::Ask {
                    model,
                    request,
                    pieces,
                    answer,
                },
                Some((agent, _)),
            ) => self.ask_model((agent, by), model, request, (pieces, answer)),
            (
                Order::Inquire {
                    model,
                    pictures,
                    query,
                    answer,
                },
                Some(_),
            ) => match self.replaced.models.get(&model).cloned() {
                None => {
                    let _ = answer.send(Err(NoAnswer::NoModel(model)));
                }
                Some(model) => {
                    let thresholds = self.config.judge_thresholds;
                    let ability = Arc::new(Typed { model, thresholds });
                    let question = Question::of_a_step(by, answer);
                    let mut inquiry = query.about(pictures);
                    inquiry.words.read = as_far_as_whole(inquiry.words.read);
                    self.member_asks(question, ability, inquiry, None, RequestKind::Check);
                }
            },
            (Order::Over(over), Some(_)) => self.replaced.until_over.push(over),
            (Order::Unwanted, _) => self.unwanted(Question::is_unwanted_step),
            (Order::GiveHand { member, answer }, Some(_)) => {
                let _ = answer.send(self.let_act(&member, &by));
            }
            (order, Some((agent, &Of::Line { run, which, .. }))) if which.may(&order) => {
                if let Some(reading) = self.reading(agent, run) {
                    reading.on_line.ask(order);
                }
            }
            // The base's check is the reviewers', and where there are any a client is refused.
            (Order::Check { answer, .. }, Some((_, Of::Client(_)))) => {
                let _ = answer.send(Check::Go);
            }
            _ => {}
        }
    }

    /// A step answered later is over, or its time is.
    fn on_came(&mut self, came: Came, agent: usize, of: Of, began: Instant) {
        let (of, came) = match (of, came) {
            (Of::Look(id, _), Came::Look(shown)) => return self.own_look_came(id, shown),
            other => other,
        };
        self.note_step(&came, agent, &of, Some(began));
        match (of, came) {
            (Of::Line { run, .. }, came) => {
                if let Some(reading) = self.reading(agent, run) {
                    reading.on_line.came(came);
                }
            }
            (Of::Action(id), Came::Verify(verdict)) => {
                self.hand_looked(&id, verdict);
            }
            (of @ Of::Client(_), Came::Check(check)) => self.client_checked(of, check),
            (Of::Round(round), came) => {
                let Unmade { run, to, base } = *round;
                let going = match (came, base) {
                    (Came::See(seen), Some(base)) => {
                        let stands_in = base.stands_in;
                        let view = seen.unwrap_or(base.view);
                        self.replaced.answer(agent, run, Base { view, stands_in })
                    }
                    (Came::Decide(reply), _) => {
                        let late = || {
                            let why = format!(
                                "`{}` had no reply",
                                self.replaced.with[agent].a_round().name()
                            );
                            Err(NoAnswer::Failed(Error::new(ErrorKind::Timeout, why)))
                        };
                        let _ = to.send(whole(reply.unwrap_or_else(late)));
                        return;
                    }
                    _ => unreachable!("a request is seen first"),
                };
                if going.own_reply {
                    self.requests.not_made(run);
                }
                for said in going.said {
                    self.note_said(said, agent, ("reply_id", &format!("r{run}")), None);
                }
                // Its reader is gone when the request was cancelled just now.
                let _ = to.send(going.reply);
                let hedged = going.hedge.is_some();
                if let Some(reading) = self.reading(agent, run) {
                    reading.call.space = going.space;
                    reading.hedge = going.hedge;
                    if hedged {
                        self.hedge_after(agent, run);
                    }
                }
            }
            _ => unreachable!("a step is answered as what it is"),
        }
    }

    /// The backup of agent `i` is asked beside the request `run` unless its reply has begun by
    /// then.
    pub(in crate::session) fn hedge_after(&self, i: usize, run: u64) {
        if let Some(backup) = &self.agents[i].backup {
            self.after(backup.after, Timer::Hedge { agent: i, run });
        }
    }

    /// Writes down what was made of a step that was not left to the base.
    pub(in crate::session) fn note_step(
        &self,
        came: &Came,
        agent: usize,
        of: &Of,
        began: Option<Instant>,
    ) {
        let (key, id) = match of {
            Of::Line { reply_id, .. } => ("reply_id", reply_id.clone()),
            Of::Round(round) => ("reply_id", format!("r{}", round.run)),
            Of::Action(id) => ("action_id", id.clone()),
            Of::Client(asked) => ("client", asked.0.name.clone()),
            Of::Team | Of::Look(..) => unreachable!("it is no step of a hand or a round"),
        };
        self.note_said(came.words(), agent, (key, &id), began);
    }

    fn note_said(
        &self,
        (step, said): Said,
        agent: usize,
        (key, id): (&str, &str),
        began: Option<Instant>,
    ) {
        let with = &self.replaced.with[agent];
        let (kind, class) = match step {
            "see" | "decide" => ("round", with.a_round().name().to_string()),
            _ => ("hand", with.a_hand().name().to_string()),
        };
        let mut record = json!({
            "kind": kind,
            "class": class,
            "step": step,
            "work": self.work.0,
            "agent": self.agents[agent].config.name,
        });
        record[key] = json!(id);
        if let Some(began) = began {
            record["ms"] = json!((Instant::now() - began).as_secs_f64() * 1000.0);
        }
        match said {
            Some(said) => record["said"] = said,
            None => record["late"] = json!(true),
        }
        self.record(record);
    }

    /// The right to act goes to `member`, as when an agent that is stuck passes it on. `by`: whose
    /// step says so.
    fn let_act(&mut self, member: &str, by: &str) -> Result<(), Refused> {
        if self.members.on() {
            let why = "the team it works in says who may act";
            return Err(Refused(why.into()));
        }
        let to = self.agents.iter().position(|agent| {
            agent.config.name == member && agent.config.may_act && agent.config.live.is_none()
        });
        let Some(to) = to.filter(|_| !self.config.read_only()) else {
            return Err(Refused(format!("no member called `{member}` may act")));
        };
        if (self.task.as_ref()).is_none_or(|task| task.state != TaskState::Running) {
            return Err(Refused("no task is running".into()));
        }
        if to != self.actor {
            self.stop_run(self.actor, Cut::Ended);
            self.move_right(to, RightMoved::Handover, say!("actor.decided", by = by));
        }
        Ok(())
    }

    // ---- questions ----

    fn ask_model(
        &mut self,
        (agent, by): (usize, String),
        model: Option<String>,
        request: Request,
        (pieces, answer): (
            Option<UnboundedSender<String>>,
            oneshot::Sender<Result<Answer, NoAnswer>>,
        ),
    ) {
        let own = model.is_none();
        let model = match model {
            None if self.agents[agent].config.thinks() => {
                let _ = answer.send(Err(NoAnswer::NoModel(String::new())));
                return;
            }
            None => match self.agents[agent].backup.as_ref() {
                Some(backup) if self.asks_backup(agent) => backup.model.clone(),
                _ => self.agents[agent].model.clone(),
            },
            Some(name) => match self.replaced.models.get(&name) {
                Some(model) => model.clone(),
                None => {
                    let _ = answer.send(Err(NoAnswer::NoModel(name)));
                    return;
                }
            },
        };
        let most = model.prices().map(|prices| most_usd(prices, &request));
        if !self.is_left(most) {
            let _ = answer.send(Err(NoAnswer::Budget));
            return;
        }
        // What a team asks for its steps is what a model is asked for them elsewhere.
        let own = own || self.thinks(agent);
        let kind = match (own, agent == self.actor) {
            _ if self.writer_of(agent).is_some() => RequestKind::Write,
            (true, true) => RequestKind::Act,
            (true, false) => RequestKind::Help,
            (false, _) => RequestKind::Check,
        };
        let call = self.out(Making {
            owner: Owner::Team,
            agent,
            model: model.name().to_string(),
            most,
            basis: None,
            step: Some((kind, None)),
            reply: Reading::Here(model.stream(request)),
        });
        self.replaced.asked.push(Asked {
            by,
            call,
            text: String::new(),
            pieces,
            answer,
        });
    }

    /// Takes the question `id` off the list.
    fn asked_over(&mut self, id: u64) -> Asked {
        let mut asked = self.replaced.asked.iter();
        let k = asked.position(|asked| asked.call.id == id);
        self.replaced.asked.remove(k.expect("it is out"))
    }

    /// A piece of the answer to the question `id`.
    pub(in crate::session) fn on_step_asked(
        &mut self,
        id: u64,
        item: Option<Result<Event, Error>>,
    ) {
        let mut asked = self.replaced.asked.iter_mut();
        let asked = asked.find(|asked| asked.call.id == id);
        let asked = asked.expect("it is out");
        let over: Result<End, Error> = match item {
            Some(Ok(Event::Sent { at })) => {
                asked.call.sent = Some(at);
                return;
            }
            Some(Ok(Event::FirstByte { .. })) => return,
            Some(Ok(Event::Text { delta, .. })) => {
                let begins = asked.text.is_empty() && !delta.is_empty();
                asked.text.push_str(&delta);
                if let Some(pieces) = &asked.pieces {
                    // Whoever wanted them may be gone, which is seen to by the answer's end.
                    let _ = pieces.send(delta);
                }
                if begins {
                    let (task, reply_id) = (asked.call.task, asked.call.reply_id.clone());
                    self.step(task, progress::Step::FirstText { reply_id });
                }
                return;
            }
            Some(Ok(Event::End { at, stop, usage })) => Ok((at, stop, usage)),
            Some(Err(error)) => Err(error),
            None => Err(unended()),
        };
        let asked = self.asked_over(id);
        let more = self.says(&asked);
        let answer = match &over {
            Ok((_, stop, usage)) => Ok(Answer {
                text: asked.text,
                usage: *usage,
                stop: *stop,
            }),
            Err(error) => Err(NoAnswer::Failed(error.clone())),
        };
        self.over(&asked.call, over, more, |_, _| {
            // The step may have gone on without it just now.
            let _ = asked.answer.send(answer);
        });
    }

    /// Nobody waits for the answer to the question `id` any more: it is cancelled, and what it
    /// cost stays unknown, as of a reply the user cut in on.
    fn ask_unwanted(&mut self, id: u64) {
        let asked = self.asked_over(id);
        let more = self.says(&asked);
        self.cut(&asked.call, Stream::BrokenOff, Some(CutReason::Ended), more);
    }

    /// What its record says of a question beside what every record of a request does.
    fn says(&self, asked: &Asked) -> Value {
        self.may_have_passwords(&asked.text);
        json!({
            "asked_by": asked.by,
            "text": ra_commands::memory::without(&asked.text),
        })
    }
}

impl Came {
    fn words(&self) -> Said {
        let refused = |why: &Refused| json!({"refused": why.0});
        match self {
            Came::See(seen) => {
                let said = seen.as_ref().map(|view| json!({"shown": view.shown()}));
                ("see", said)
            }
            Came::Decide(reply) => {
                let said = reply.as_ref().map(|reply| match reply {
                    Ok(_) => json!("replied"),
                    Err(none) => json!({"failed": none.clone().error().words()}),
                });
                ("decide", said)
            }
            Came::Find(found) => {
                let said = found.as_ref().map(|found| match found {
                    Ok(place) => json!({"at": place.point(), "how": place.words()}),
                    Err(why) => refused(why),
                });
                ("find", said)
            }
            Came::Act(outcome) => {
                let said = outcome.as_ref().map(|outcome| match outcome {
                    Ok(sent) => json!({"sent": sent.id()}),
                    Err(why) => refused(why),
                });
                ("act", said)
            }
            Came::Check(check) => {
                let said = check.as_ref().map(|check| match check {
                    Check::Go => json!("go"),
                    Check::Ask(question) => json!({"ask": question}),
                    Check::No(why) => json!({"no": why}),
                });
                ("check", said)
            }
            Came::Verify(verdict) => ("verify", verdict.as_ref().map(|verdict| json!(verdict))),
            Came::Look(_) => unreachable!("its record is its own (`own_look_came`)"),
        }
    }
}
