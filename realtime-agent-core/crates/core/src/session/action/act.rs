//! An agent's action, from its line to the gate: where it lands, whether it goes, and sending it.
//! Each is a step the agent's hand may have rewritten (`replaced.rs`); one it leaves alone is done
//! here, there and then. The line is one of a reply's ([`Session::act`]), or the only one of what
//! an action of the Live agent's is read as ([`Session::lands`], [`Session::goes`]).

use std::borrow::Cow;
use std::sync::Arc;
use std::task::{Poll, ready};
use std::time::Duration;

use ra_commands::{Points, Space, acts_on, respaced, split_description};
use ra_protocol::{Act, Action, Check as Checks, Confirm, CoreMessage};
use tokio::time::Instant;

use super::alone::question;
use super::{effect, looks};
use crate::cx::{Cx, Order, Refused, Step};
use crate::hand::{Check, Effect, Hand, HandLimits, Outcome, Permit, Place, Proposal, Sent};
use crate::locate::{self, Found, Want};
use crate::member::Did;
use crate::progress;
use crate::session::checks::review;
use crate::session::members::replaced::{Begun, Came, Of};
use crate::session::request::tell::Whom;
use crate::session::screen::looks::not_before;
use crate::session::{Cut, Dispatch, Flow, Run, Seen, Session, Track, What, on_screen};

/// The steps about one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::session) enum Which {
    Find,
    Act,
    Check,
}

impl Which {
    /// Whether `order` may be asked for inside this step.
    pub(in crate::session) fn may(self, order: &Order) -> bool {
        match order {
            Order::Find { .. } => self == Which::Find,
            Order::Check { .. } => self != Which::Find,
            Order::Act { .. }
            | Order::Permit { .. }
            | Order::Send { .. }
            | Order::Effect { .. } => self == Which::Act,
            Order::Ask { .. }
            | Order::Inquire { .. }
            | Order::Unwanted
            | Order::Over(_)
            | Order::GiveHand { .. }
            | Order::Fact(_)
            | Order::Say(_)
            | Order::Pause(_) => false,
        }
    }
}

/// How far the steps about the line at the head of a reply have come.
#[derive(Default)]
pub(in crate::session) struct OnLine {
    /// Its number among all the lines with an action, once it has one.
    number: Option<u64>,
    /// The steps the hand has left to the base, by [`Which`].
    left: [bool; 3],
    /// What it answers itself.
    own: Option<Box<Own>>,
}

#[derive(Default)]
struct Own {
    find: Option<Stand<Result<Place<'static>, Refused>>>,
    act: Option<Stand<Outcome>>,
    check: Option<Stand<Check>>,
    /// What its steps have asked for and not got yet.
    asked: Vec<Order>,
    /// The action as the reviewers let it go, which may have moved with its control.
    approved: Option<Action>,
    /// The line's action, once it is sent, and how the reply goes on after it.
    sent: Option<(Sent<'static>, Flow)>,
}

/// Where a step stands that the hand answers itself.
enum Stand<T> {
    UnderWay,
    /// Its answer; `None` when its time was over.
    Is(Option<T>),
}

impl OnLine {
    /// One of its steps asks for `order`.
    pub(in crate::session) fn ask(&mut self, order: Order) {
        self.own.get_or_insert_default().asked.push(order);
    }

    /// One of its steps is answered.
    pub(in crate::session) fn came(&mut self, came: Came) {
        let own = self.own.get_or_insert_default();
        match came {
            Came::Find(found) => own.find = Some(Stand::Is(found)),
            Came::Act(outcome) => own.act = Some(Stand::Is(outcome)),
            Came::Check(check) => own.check = Some(Stand::Is(check)),
            Came::See(_) | Came::Decide(_) | Came::Verify(_) | Came::Look(_) => {
                unreachable!("not a step about a line")
            }
        }
    }

    fn sent(&self) -> Option<&Sent<'static>> {
        Some(&self.own.as_ref()?.sent.as_ref()?.0)
    }
}

/// What a step about a line comes to.
trait Comes: Clone + Send + 'static {
    const WHICH: Which;
    fn came(this: Option<Self>) -> Came;
    fn limit(limits: &HandLimits) -> Duration;
    fn stand(own: &mut Own) -> &mut Option<Stand<Self>>;
}

impl Comes for Result<Place<'static>, Refused> {
    const WHICH: Which = Which::Find;
    fn came(this: Option<Self>) -> Came {
        Came::Find(this)
    }
    fn limit(limits: &HandLimits) -> Duration {
        limits.find
    }
    fn stand(own: &mut Own) -> &mut Option<Stand<Self>> {
        &mut own.find
    }
}

impl Comes for Outcome {
    const WHICH: Which = Which::Act;
    fn came(this: Option<Self>) -> Came {
        Came::Act(this)
    }
    fn limit(limits: &HandLimits) -> Duration {
        limits.act
    }
    fn stand(own: &mut Own) -> &mut Option<Stand<Self>> {
        &mut own.act
    }
}

impl Comes for Check {
    const WHICH: Which = Which::Check;
    fn came(this: Option<Self>) -> Came {
        Came::Check(this)
    }
    fn limit(limits: &HandLimits) -> Duration {
        limits.check
    }
    fn stand(own: &mut Own) -> &mut Option<Stand<Self>> {
        &mut own.check
    }
}

/// The line being read, and when it arrived.
#[derive(Clone, Copy)]
struct Line<'a> {
    agent: usize,
    text: &'a str,
    at: Instant,
    /// Its text is still being written.
    more: bool,
}

/// The action of the line that `run` is reading, as a hand is shown it. A macro, so that the
/// session's other fields can still be changed while it is lent.
macro_rules! proposal {
    ($session:expr, $run:expr, $on:expr, $action:expr) => {{
        // One that is for no task is for what the user asked aloud.
        let task = ($session.task.as_ref()).filter(|_| $run.call.task != 0);
        let (task, said) = match task {
            Some(task) => (Cow::Borrowed(&*task.text), Cow::Borrowed(&*task.user)),
            None => {
                let asked = $session.live_request().unwrap_or_default();
                (Cow::Owned(asked), Cow::Owned(Vec::new()))
            }
        };
        let frame = $session
            .world
            .frame
            .as_ref()
            .expect("an action is sent on a frame");
        Proposal {
            work: $session.work,
            who: Cow::Borrowed(&$session.agents[$on.agent].config.name),
            number: $run.on_line.number.expect("the line being read has one"),
            line: Cow::Borrowed($on.text),
            action: Cow::Borrowed($action),
            confirm: $run.confirm.as_deref().map(Cow::Borrowed),
            task,
            said,
            frame: frame.meta.frame_id,
            picture: Cow::Borrowed(&frame.jpeg),
        }
    }};
}

impl Run {
    /// What a hand has the user asked before the action, unless its model asks something.
    fn asks_first(&mut self, a: &Proposal<'_>) {
        if let Some(question) = &a.confirm {
            self.confirm.get_or_insert_with(|| question.to_string());
        }
    }

    /// The action as the reviewers let it go, when the hand had asked them.
    fn take_approved(&mut self, action: &mut Action) {
        let approved = (self.on_line.own.as_mut()).and_then(|own| own.approved.take());
        if let Some(approved) = approved {
            *action = approved;
        }
    }
}

/// The frame the gate is to check an action of `run` on: a newer one than the reply's when its
/// target was found there.
fn judged_on(run: &Run, found: Option<&Found>) -> ra_protocol::FrameId {
    (found.and_then(|found| found.frame)).map_or(run.basis, |frame| frame.max(run.basis))
}

/// The action at the place a hand gives for it.
fn at_place(action: &Action, at: &Place<'static>) -> (Action, Option<Found>) {
    let mut action = action.clone();
    let found = at.found.as_deref().cloned();
    if let Some(found) = &found {
        locate::aim(&mut action, found.at);
    }
    (action, found)
}

/// Why an action was not sent whose step is over.
fn unsent(outcome: Option<Outcome>) -> Refused {
    match outcome {
        Some(Err(why)) => why,
        Some(Ok(_)) => Refused("nothing was sent for it".into()),
        None => late("it was not sent"),
    }
}

fn late(what: &str) -> Refused {
    Refused(format!("{what} in time"))
}

impl Session {
    /// The action of `line`, which agent `i`'s reply `run` is reading; `numbered` is the control
    /// the line names by its number, if it does.
    pub(in crate::session) fn act(
        &mut self,
        i: usize,
        run: &mut Run,
        line: &str,
        at: Instant,
        action: Action,
        numbered: Option<Want>,
    ) -> Flow {
        let on = Line {
            agent: i,
            text: line,
            at,
            more: false,
        };
        let done = if run.on_line.sent().is_none()
            && let Some(flow) = self.may_not(i, run, line)
        {
            self.line_over(run);
            Poll::Ready(Ok(flow))
        } else {
            self.act_on(run, on, action, numbered)
        };
        match done {
            Poll::Pending => Flow::Blocked,
            Poll::Ready(Ok(flow)) => flow,
            Poll::Ready(Err(Refused(why))) => {
                self.done(run, line, What::Bad(why), Flow::Stop(Cut::NotRun))
            }
        }
    }

    /// Sends what there is of a `type` that the model is still writing, for which nothing is to be
    /// found, asked or checked first (`typing.rs`).
    pub(in crate::session) fn sends_beginning(
        &mut self,
        i: usize,
        run: &mut Run,
        line: &str,
        at: Instant,
        action: Action,
    ) -> Result<Flow, Refused> {
        let on = Line {
            agent: i,
            text: line,
            at,
            more: true,
        };
        run.on_line.number = Some(self.replaced.next_line());
        let permit = self.permit(run, i, action, None);
        let sent = permit.map(|permit| self.sends(run, on, permit));
        self.line_over(run);
        sent
    }

    /// Finds where the action of `line` lands, which came at `at` and is the only one of `run`, an
    /// action of the Live agent `i`: ready once it is known, and [`Self::goes`] goes by it.
    pub(in crate::session) fn lands(
        &mut self,
        i: usize,
        run: &mut Run,
        line: &str,
        at: Instant,
        action: &Action,
        numbered: &Option<Want>,
    ) -> Poll<Result<(), Refused>> {
        let on = Line {
            agent: i,
            text: line,
            at,
            more: false,
        };
        self.finds(run, on, action, numbered.clone())
            .map(|found| found.map(|_| ()))
    }

    /// Carries that action out, once it is known where it lands and the right to act is held:
    /// ready when it is sent and the hand has done with it, or with why it is not sent.
    pub(in crate::session) fn goes(
        &mut self,
        i: usize,
        run: &mut Run,
        line: &str,
        at: Instant,
        action: Action,
        numbered: Option<Want>,
    ) -> Poll<Result<Flow, Refused>> {
        let on = Line {
            agent: i,
            text: line,
            at,
            more: false,
        };
        self.act_on(run, on, action, numbered)
    }

    // Inlined, as the two below: apart, what they find is copied once more for each line.
    #[inline(always)]
    fn act_on(
        &mut self,
        run: &mut Run,
        on: Line<'_>,
        action: Action,
        numbered: Option<Want>,
    ) -> Poll<Result<Flow, Refused>> {
        let done = ready!(match run.on_line.sent().is_some() {
            true => self.act_goes_on(run, on, &action),
            false => self.acts(run, on, action, numbered),
        });
        self.line_over(run);
        Poll::Ready(done)
    }

    /// The steps about the line at the head of `run` are over.
    #[inline(always)]
    fn line_over(&mut self, run: &mut Run) {
        if std::mem::take(&mut run.on_line).own.is_some() {
            self.replaced.forget_line(run.call.id);
        }
    }

    /// Why the reply sends no action at all, whatever the line says.
    fn may_not(&mut self, i: usize, run: &mut Run, line: &str) -> Option<Flow> {
        let (why, flow) = if !run.acting {
            ("you cannot act", Flow::Continue)
        } else if i != self.actor {
            // It handed the right on, or a new task began: this reply acts no more.
            return Some(Flow::Stop(Cut::Lost));
        } else if let Some(why) = not_before(&run.looks) {
            (why, Flow::Stop(Cut::Ended))
        } else if self.asks_already(line) {
            let why = "the user is being asked about it already, and it is done when they say yes";
            (why, Flow::Stop(Cut::Ended))
        } else if self.at_most_actions() {
            // The task has taken the actions it may: this one is not sent, and the task ends.
            self.stop_at_most_actions();
            let why = "the task has taken as many actions as it may";
            (why, Flow::Stop(Cut::Ended))
        } else {
            return None;
        };
        Some(self.done(run, line, What::Bad(why.into()), flow))
    }

    /// Finds where the action lands, has it checked and sends it. The line stays at the head of
    /// the reply while something is waited for, and comes here again on the next input.
    fn acts(
        &mut self,
        run: &mut Run,
        on: Line<'_>,
        mut action: Action,
        numbered: Option<Want>,
    ) -> Poll<Result<Flow, Refused>> {
        let i = on.agent;
        // Where it lands, before the right to act is needed: the shell may be asked.
        let found = ready!(self.finds(run, on, &action, numbered))?;
        if let Some(found) = &found {
            locate::aim(&mut action, found.at);
        }
        if !self.has_right(i)
            || run
                .after_epoch
                .is_some_and(|epoch| self.world.epoch <= epoch)
        {
            return Poll::Pending;
        }
        let found =
            ready!(self.run_reveal(i, run, on.text, on.at, found, &mut action)).map_err(Refused)?;
        self.serve(run, on, &action);
        if run.on_line.sent().is_some() {
            return self.act_goes_on(run, on, &action);
        }
        let place = Place::of(found.as_ref());
        let act = |hand: Arc<dyn Hand>, cx: &Cx, a: &Proposal<'_>| hand.act(cx, a, &place);
        match ready!(self.step_of(run, on, &action, act)) {
            None => self.base_acts(run, on, action, found),
            Some(outcome) => Poll::Ready(Err(unsent(outcome))),
        }
    }

    /// Where the line's action lands; `None` for one without a point.
    #[inline(always)]
    fn finds(
        &mut self,
        run: &mut Run,
        on: Line<'_>,
        action: &Action,
        numbered: Option<Want>,
    ) -> Poll<Result<Option<Found>, Refused>> {
        run.on_line
            .number
            .get_or_insert_with(|| self.replaced.next_line());
        if run.lands_as_given()
            && numbered.is_none()
            && let Some(at) = locate::point(action)
        {
            return Poll::Ready(Ok(Some(Found::given(at))));
        }
        self.serve_find(run, on, action, &numbered);
        let find = |hand: Arc<dyn Hand>, cx: &Cx, a: &Proposal<'_>| hand.find(cx, a);
        Poll::Ready(match ready!(self.step_of(run, on, action, find)) {
            None => {
                let found = self.run_locate(on.agent, run, on.text, action, numbered);
                ready!(found).map_err(Refused)
            }
            Some(Some(place)) => place.map(|place| place.found.map(Cow::into_owned)),
            Some(None) => Err(late("where it lands was not found out")),
        })
    }

    /// The line's action is sent, and the hand's step that sent it still under way: the reply
    /// goes on with the next line once that is over.
    fn act_goes_on(
        &mut self,
        run: &mut Run,
        on: Line<'_>,
        action: &Action,
    ) -> Poll<Result<Flow, Refused>> {
        self.serve(run, on, action);
        let own = run.on_line.own.as_mut().expect("the caller saw it");
        let Some(Stand::Is(outcome)) = &own.act else {
            return Poll::Pending;
        };
        // What it says of an action that was sent changes nothing about that one.
        let failed = match outcome {
            Some(Err(Refused(why))) => Some(why.clone()),
            _ => None,
        };
        let (_, flow) = own.sent.take().expect("the caller saw it");
        Poll::Ready(Ok(match failed {
            Some(why) => {
                let note = format!("After `{}`: {why}.", on.text);
                self.tell(Whom::Agent(on.agent), note);
                match flow {
                    Flow::Continue => Flow::Stop(Cut::NotRun),
                    flow => flow,
                }
            }
            None => flow,
        }))
    }

    /// Asks the hand for a step about the line, once, and says how it stands: `Ready(None)` when
    /// the base is to do it, `Pending` while the hand has not answered, and `Some(None)` when it
    /// took too long.
    fn step_of<T: Comes>(
        &mut self,
        run: &mut Run,
        on: Line<'_>,
        action: &Action,
        ask: impl FnOnce(Arc<dyn Hand>, &Cx, &Proposal<'_>) -> Step<T>,
    ) -> Poll<Option<Option<T>>> {
        if self.replaced.with(on.agent).hand.is_none() || run.on_line.left[T::WHICH as usize] {
            return Poll::Ready(None);
        }
        if let Some(own) = &mut run.on_line.own
            && let Some(stand) = T::stand(own)
        {
            return match stand {
                Stand::UnderWay => Poll::Pending,
                Stand::Is(this) => Poll::Ready(Some(this.clone())),
            };
        }
        let (work, limit) = (
            self.work,
            T::limit(&self.replaced.with(on.agent).hand_limits),
        );
        let begun = {
            let a = proposal!(self, run, on, action);
            self.replaced
                .begin(on.agent, Some(work), limit, T::came, |with, cx| {
                    ask(with.a_hand(), cx, &a)
                })
        };
        let of = Of::Line {
            run: run.call.id,
            reply_id: run.call.reply_id.clone(),
            which: T::WHICH,
        };
        let stand = match begun {
            Begun::Base => {
                run.on_line.left[T::WHICH as usize] = true;
                return Poll::Ready(None);
            }
            Begun::Now(this) => {
                self.note_step(&T::came(Some(this.clone())), on.agent, &of, None);
                Stand::Is(Some(this))
            }
            Begun::Later(future) => {
                self.replaced.drive(of, future);
                Stand::UnderWay
            }
        };
        let own = run.on_line.own.get_or_insert_default();
        match T::stand(own).insert(stand) {
            Stand::UnderWay => Poll::Pending,
            Stand::Is(this) => Poll::Ready(Some(this.clone())),
        }
    }

    /// The base's part of `find`, for a hand that asks for it.
    fn serve_find(
        &mut self,
        run: &mut Run,
        on: Line<'_>,
        action: &Action,
        numbered: &Option<Want>,
    ) {
        let Some(own) = &mut run.on_line.own else {
            return;
        };
        let find = |order: &mut Order| matches!(order, Order::Find { .. });
        let asked: Vec<Order> = own.asked.extract_if(.., find).collect();
        for order in asked {
            let Order::Find { a, answer } = order else {
                unreachable!("taken out as one")
            };
            let found = match self.is_this(run, &a) {
                Err(why) => Err(why),
                Ok(()) => match self.run_locate(on.agent, run, on.text, action, numbered.clone()) {
                    Poll::Pending => {
                        run.on_line.ask(Order::Find { a, answer });
                        continue;
                    }
                    Poll::Ready(found) => found
                        .map(|found| Place {
                            found: found.map(Cow::Owned),
                        })
                        .map_err(Refused),
                },
            };
            let _ = answer.send(found);
        }
    }

    /// Serves what the hand's `act` and `check` ask for, as far as that goes now. `action` is the
    /// line's, as it stands before the hand's `act`.
    fn serve(&mut self, run: &mut Run, on: Line<'_>, action: &Action) {
        let Some(own) = &mut run.on_line.own else {
            return;
        };
        for order in std::mem::take(&mut own.asked) {
            if let Some(waits) = self.serve_one(run, on, action, order) {
                run.on_line.ask(waits);
            }
        }
    }

    /// Returns the order when it cannot be answered yet.
    fn serve_one(
        &mut self,
        run: &mut Run,
        on: Line<'_>,
        action: &Action,
        order: Order,
    ) -> Option<Order> {
        match order {
            Order::Act { a, at, answer } => {
                let sent = match self.is_this(run, &a) {
                    Err(why) => Err(why),
                    Ok(()) => {
                        run.asks_first(&a);
                        let (action, found) = at_place(action, &at);
                        match self.base_acts(run, on, action, found) {
                            Poll::Pending => return Some(Order::Act { a, at, answer }),
                            Poll::Ready(acted) => acted.map(|flow| self.note_sent(run, flow)),
                        }
                    }
                };
                let _ = answer.send(sent);
            }
            Order::Check { a, at, answer } => {
                let check = match self.is_this(run, &a) {
                    Err(Refused(why)) => Check::No(why),
                    Ok(()) => {
                        let (mut action, found) = at_place(action, &at);
                        match self.reviewed(run, on, &mut action, found.as_ref()) {
                            Poll::Pending => return Some(Order::Check { a, at, answer }),
                            Poll::Ready(Ok(())) => {
                                run.on_line.own.get_or_insert_default().approved = Some(action);
                                Check::Go
                            }
                            Poll::Ready(Err(Refused(why))) => Check::No(why),
                        }
                    }
                };
                let _ = answer.send(check);
            }
            Order::Permit { a, at, answer } => {
                let permit = self.is_this(run, &a).and_then(|()| {
                    run.asks_first(&a);
                    let (mut action, found) = at_place(action, &at);
                    run.take_approved(&mut action);
                    self.permit(run, on.agent, action, found)
                });
                let _ = answer.send(permit);
            }
            Order::Send { permit, answer } => {
                let sent = match self.void(run, &permit) {
                    Some(why) => Err(Refused(why.into())),
                    None => {
                        let flow = self.sends(run, on, permit);
                        Ok(self.note_sent(run, flow))
                    }
                };
                let _ = answer.send(sent);
            }
            Order::Effect { id, answer } => {
                if run.on_line.sent().is_none_or(|sent| sent.id != id) {
                    return None;
                }
                let Some(verdict) = self.last_effect(run) else {
                    return Some(Order::Effect { id, answer });
                };
                let _ = answer.send(verdict);
            }
            Order::Find { .. }
            | Order::Ask { .. }
            | Order::Inquire { .. }
            | Order::Unwanted
            | Order::Over(_)
            | Order::GiveHand { .. }
            | Order::Say(_)
            | Order::Fact(_)
            | Order::Pause(_) => unreachable!("served elsewhere"),
        }
        None
    }

    /// Whether `a` is the action of the line being read, still to be sent.
    fn is_this(&self, run: &Run, a: &Proposal<'_>) -> Result<(), Refused> {
        let why = if a.work != self.work {
            "the work it was meant for is over"
        } else if run.on_line.number != Some(a.number) {
            "the reply has gone on to another line"
        } else if run.on_line.sent().is_some() {
            "the line's action is sent already"
        } else {
            return Ok(());
        };
        Err(Refused(why.into()))
    }

    /// Keeps what the hand is told of the line's action, which is sent.
    fn note_sent(&mut self, run: &mut Run, flow: Flow) -> Sent<'static> {
        let Some(What::Action(id)) = run.cmds.last().map(|cmd| &cmd.what) else {
            unreachable!("the caller sent it")
        };
        let track = self.world.actions.get(id);
        let sent = Sent {
            work: self.work,
            id: Cow::Owned(id.clone()),
            line: Cow::Owned(run.cmds.last().expect("seen above").line.clone()),
            action: Cow::Owned(track.map_or(Action::Wait { ms: 0 }, |track| track.action.clone())),
            ran: None,
        };
        run.on_line.own.get_or_insert_default().sent = Some((sent.clone(), flow));
        sent
    }

    /// The base's `act`: the hand's `check`, or the reviewers', and then to the gate.
    fn base_acts(
        &mut self,
        run: &mut Run,
        on: Line<'_>,
        mut action: Action,
        found: Option<Found>,
    ) -> Poll<Result<Flow, Refused>> {
        let place = Place::of(found.as_ref());
        let check = |hand: Arc<dyn Hand>, cx: &Cx, a: &Proposal<'_>| hand.check(cx, a, &place);
        match ready!(self.step_of(run, on, &action, check)) {
            None => ready!(self.reviewed(run, on, &mut action, found.as_ref()))?,
            Some(check) => {
                match question(check, on.text) {
                    Ok(None) => {}
                    Ok(Some(question)) => {
                        run.confirm.get_or_insert(question);
                    }
                    Err(why) => return Poll::Ready(Err(self.not_run(on.agent, why))),
                }
                run.take_approved(&mut action);
            }
        }
        let permit = self.permit(run, on.agent, action, found)?;
        Poll::Ready(Ok(self.sends(run, on, permit)))
    }

    /// What the reviewers the team is configured with say of the action, which they may have
    /// moved with its control.
    fn reviewed(
        &mut self,
        run: &mut Run,
        on: Line<'_>,
        action: &mut Action,
        found: Option<&Found>,
    ) -> Poll<Result<(), Refused>> {
        if !self.path(on.agent).checked() {
            return Poll::Ready(Ok(()));
        }
        let reviewed = self.review(review::Intent {
            agent: on.agent,
            owner: &run.call.reply_id,
            line: on.text,
            action: Some(action),
            basis: found
                .and_then(|found| found.frame)
                .unwrap_or(run.proposed_on),
            located: found,
        });
        Poll::Ready(match ready!(reviewed) {
            Ok(approved) => {
                *action = approved.expect("the intent was an action");
                run.refresh(self.world.frame.as_ref().unwrap());
                Ok(())
            }
            Err(why) => Err(self.not_run(on.agent, why)),
        })
    }

    /// An action that a check stopped: the agent is told to look again.
    fn not_run(&mut self, i: usize, why: String) -> Refused {
        let note = format!("No input ran. {why}. Reassess on a fresh screen.");
        self.tell(Whom::Agent(i), note);
        Refused(why)
    }

    /// Leave for agent `i` to send `action`, the one of the line that `run` is reading, at the
    /// place `found`. This and [`Self::permit_alone`] are the ways there are to a permit.
    fn permit(
        &mut self,
        run: &mut Run,
        i: usize,
        action: Action,
        found: Option<Found>,
    ) -> Result<Permit, Refused> {
        // A reply is dropped with the work it is for; what Live reads on over a change of the work
        // has its own with it.
        if run.work.is_some_and(|work| work != self.work) {
            return Err(Refused("the work it was meant for is over".into()));
        }
        if let Some(why) = self.gone(run, &action) {
            return Err(Refused(why));
        }
        Ok(Permit {
            work: self.work,
            agent: i,
            epoch: self.world.epoch,
            run: run.call.id,
            number: run.on_line.number.expect("it is being read"),
            frame: judged_on(run, found.as_ref()),
            until: Instant::now() + self.replaced.with(i).hand_limits.permit,
            action,
            found,
        })
    }

    /// The same for an action of no reply (`alone.rs`), which is sent as soon as it has it.
    pub(super) fn permit_alone(
        &self,
        agent: usize,
        frame: ra_protocol::FrameId,
        action: Action,
        found: Option<Found>,
    ) -> Permit {
        Permit {
            work: self.work,
            agent,
            epoch: self.world.epoch,
            // The numbers of requests and of lines go up from 1.
            run: 0,
            number: 0,
            frame,
            until: Instant::now() + self.replaced.with(agent).hand_limits.permit,
            action,
            found,
        }
    }

    /// Why `permit`, which was out of the session's hands, is no leave to send the action of the
    /// line that `run` is reading.
    fn void(&self, run: &Run, permit: &Permit) -> Option<&'static str> {
        if permit.work != self.work {
            Some("the work it was given for is over")
        } else if permit.agent != self.actor && !self.is_live(permit.agent)
            || !self.has_right(permit.agent)
            || permit.epoch != self.world.epoch
        {
            Some("the right to act it was given under is over")
        } else if (permit.run, Some(permit.number)) != (run.call.id, run.on_line.number) {
            Some("it was given for another action")
        } else if run.on_line.sent().is_some() {
            Some("the line's action is sent already")
        } else if permit.frame != judged_on(run, permit.found.as_ref()) {
            Some("it was given on another frame")
        } else if Instant::now() >= permit.until {
            Some("its time is over")
        } else {
            None
        }
    }

    /// Sends the action of `permit`, which is used up, and says how the reply goes on after it.
    fn sends(&mut self, run: &mut Run, on: Line<'_>, permit: Permit) -> Flow {
        let (i, line) = (on.agent, on.text);
        let Permit {
            action,
            found: located,
            ..
        } = permit;
        let hand = &self.replaced.with(i).hand;
        run.awaits_effect = (hand.as_ref())
            .is_some_and(|hand| hand.wait_for_effect(&proposal!(self, run, on, &action)));
        run.progress = true;
        run.located = None;
        self.next_action += 1;
        let action_id = format!("a{}", self.next_action);
        if self.path(i).checked() {
            self.follow_action(i, &run.call.reply_id, &action_id);
        }
        let confirm = run.confirm.take().map(|text| Confirm {
            text: text.into(),
            timeout_ms: self.config.confirm_timeout_ms,
            about: None,
            folder: None,
        });
        let confirm = match (&located, split_description(line).0) {
            (Some(found), Some(said)) => self.sight_confirm(found, said, confirm),
            _ => confirm,
        };
        let (kind, points) = on_screen(&action, run.geometry);
        // In conversation Live acts for no task: what it does is an operation.
        let for_task = run.call.task != 0;
        let task = match for_task {
            true => run.call.task,
            false => self.operation.as_ref().map_or(0, |now| now.id),
        };
        if run.acts == 0 && for_task {
            self.world.changes.acted(Instant::now());
        }
        // Live names what it acts on by its number, which says nothing to the user.
        let control = located.as_ref().and_then(|found| found.control.as_ref());
        let control = control
            .filter(|_| !for_task)
            .and_then(|control| control.name.clone());
        let pixels = Space {
            points: Points::Pixels,
            from: [0.0; 2],
            ..run.call.space
        };
        self.dispatch(Dispatch {
            in_pixels: respaced(line, &run.call.space, &pixels),
            task,
            agent: i,
            action_id: action_id.clone(),
            reply: Some(run.reply_of_line()),
            apart: run.goes_on(),
            reply_id: run.call.reply_id.clone(),
            line: line.to_string(),
            stamps: run.stamps(on.at),
            action,
            confirm,
            guard: None,
            steps: true,
            screen: Some(run.screen.clone()),
            located,
            more: on.more,
            anyway: run.anyway(),
        });
        // An agent that may not act sends nothing, and there is nothing to follow.
        if self.replaced.with(i).hand.is_some()
            && let Some(track) = self.world.actions.get_mut(&action_id)
        {
            track.by_steps = Some(Box::new(looks::BySteps::new(self.work)));
        }
        if let Some(task) = self.task.as_mut().filter(|_| for_task) {
            task.actions += 1;
        }
        self.step(
            task,
            progress::Step::Action {
                action_id: action_id.clone(),
                reply_id: run.call.reply_id.clone(),
                agent: self.agents[i].config.name.clone(),
                line: match on.more {
                    true => format!("{line}…"),
                    false => line.to_string(),
                },
                description: acts_on(line).or(control),
                kind,
                points,
            },
        );
        run.acts += 1;
        let flow = if for_task && self.at_most_actions() {
            // The task's last action: the reply is read no further, so that this action and
            // those before it run to their end, and the agent is told. It may still say
            // that the task is done.
            let note = format!(
                "This task may take {} actions and has taken them: another action ends it \
                 as stopped. Write `done` if the screenshot shows it finished.",
                self.config.task_max_actions.unwrap_or_default()
            );
            self.tell(Whom::Agent(i), note);
            Flow::Stop(Cut::Ended)
        } else if run.thinks.is_none() && run.acts >= self.config.actions_per_reply {
            Flow::Stop(Cut::Limit)
        } else {
            Flow::Continue
        };
        // Of one whose text is still being written, once that is whole.
        if !on.more {
            self.agent_did(i, || Did::Sent(line.into()));
        }
        self.done(run, line, What::Action(action_id), flow)
    }

    /// What is different after the last action the reply sent, once that is known.
    fn last_effect(&self, run: &Run) -> Option<Effect> {
        let none = |text: String| Effect {
            changed: false,
            text,
        };
        let id = run.cmds.iter().rev().find_map(|cmd| match &cmd.what {
            What::Action(id) => Some(id),
            _ => None,
        });
        let Some(track) = id.and_then(|id| self.world.actions.get(id)) else {
            return Some(none("it is not followed".into()));
        };
        if !track.known() {
            return None;
        }
        // One that shows nothing by itself says what the screen did all the same.
        Some(track.since().cloned().unwrap_or_else(|| Effect {
            changed: track.has_changed() == Some(true),
            ..none(track.outcome().unwrap_or_default())
        }))
    }

    /// Whether the reply waits to see what is different after its last action before its next line
    /// ([`Hand::wait_for_effect`]). When nothing is, that ends it.
    pub(in crate::session) fn awaits_effect(&self, run: &mut Run) -> bool {
        if !run.awaits_effect {
            return false;
        }
        match self.last_effect(run) {
            None => return true,
            Some(effect) if !effect.changed => run.stopped = Some(Cut::NotRun),
            Some(_) => {}
        }
        run.awaits_effect = false;
        false
    }

    /// Sends an action to the gate and follows it until the screen is at rest after it: the one
    /// way every action goes, a model's, an instant command's or a policy's, so that each is
    /// tracked, recorded and timed alike.
    pub(in crate::session) fn dispatch(&mut self, mut d: Dispatch) {
        if self.config.read_only() || !self.agents[d.agent].config.may_act {
            return;
        }
        self.operation_acts(d.task);
        self.may_be_password(&d.action);
        let front = self.works(&d.action, d.located.is_some());
        if let Action::Open { prefer, .. } = &mut d.action
            && prefer.is_empty()
        {
            *prefer = self.works_in();
        }
        if let Some(at) = locate::point(&d.action) {
            let window = self.world.frame.as_ref().and_then(Seen::window);
            self.world.aimed = Some((window, at));
        }
        // Its target was found on a newer frame than the action was decided on: it goes there,
        // and the control is judged by what that window showed.
        let newer = d
            .located
            .as_ref()
            .and_then(|found| found.frame)
            .filter(|frame| *frame > d.stamps.frame_id);
        let basis_frame = newer.unwrap_or(d.stamps.frame_id);
        let mut shown_on = basis_frame;
        if newer.is_some()
            && let Some(frame) = &self.world.frame
        {
            shown_on = frame.meta.frame_id;
            d.screen = Some(effect::Screen::of(&frame.meta));
        }
        self.records
            .keep(basis_frame, format!("{}-decided", d.action_id));
        // A policy's are in its own records, with all it saw.
        if let Some(table) = d
            .screen
            .as_ref()
            .and_then(|screen| screen.elements.as_ref())
        {
            self.record_controls(d.task, shown_on, table);
        }
        let target_pid = d.located.as_ref().and_then(|found| found.pid);
        let control = d.located.as_ref().and_then(|found| found.control.clone());
        let look = d.screen.filter(|_| effect::shows(&d.action));
        let look = look.map(|basis| {
            let last = self.world.aimed.filter(|(of, _)| *of == basis.window);
            effect::Look {
                near: effect::place(&d.action).or(last.map(|(_, at)| at)),
                basis,
                soon: None,
                seen: None,
            }
        });
        let apart_from = d.apart.then(|| d.reply_id.clone());
        self.world.actions.insert(
            d.action_id.clone(),
            Track {
                task: d.task,
                agent: d.agent,
                reply_id: d.reply_id,
                line: d.line,
                in_pixels: d.in_pixels,
                stamps: d.stamps,
                fin: None,
                times: None,
                settled: None,
                way: None,
                action: d.action.clone(),
                look,
                effect: None,
                resolved: None,
                recorded: false,
                steps: d.steps,
                located: d.located,
                front,
                asked: d.confirm.is_some() && d.guard.is_none(),
                guarded: d.guard.is_some(),
                by_steps: None,
                written: None,
                cut_short: None,
            },
        );
        if let Some(task) = self.task.as_mut().filter(|task| task.id == d.task) {
            task.replanned = false;
        }
        self.send(CoreMessage::Act(Act {
            action_id: d.action_id,
            epoch: self.world.epoch,
            agent: self.agents[d.agent].config.name.clone(),
            basis_frame,
            reply_id: d.reply,
            apart_from,
            action: d.action,
            check: match d.anyway {
                true => Checks::Skip {},
                false => Checks::Auto {},
            },
            confirm: d.confirm,
            guard: d.guard,
            target_pid,
            control,
            more: d.more,
        }));
    }
}
