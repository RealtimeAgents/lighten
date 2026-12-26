//! The actions of a call of Live's go through the hand as a reply's do (`session/action/act.rs`): each is
//! read as a reply of that one line, to the picture its model had been shown when it decided.
//!
//! What is Live's own is what makes a call of several. The places of all its actions are found
//! before the first is sent, and none runs when one is not found. And its loop reads on over a
//! change of the work, where a reply is dropped: what the model decided for the work before is
//! void by the work it was decided for ([`Run::work`]), whatever it waits for.

use std::collections::VecDeque;
use std::task::{Poll, ready};

use ra_commands::acts_on;
use ra_protocol::Action;
use tokio::time::Instant;

use super::{Basis, CallState, LiveMode, Pending, Planned, Refusal};
use crate::cx::Refused;
use crate::locate::Want;
use crate::session::action::locate::Locate;
use crate::session::request::tell::Whom;
use crate::session::task::operations::By;
use crate::session::{Call, Cut, Flow, Run, Session, What};

/// What a call is told whose work is another by now, or over.
const OUTLIVED: &str = "something new was said or decided after you decided this. Go by what you \
                        were told last, and by the newest picture.";

/// What the lines of a call are told that would be more than an operation may take.
const AT_MOST: &str = "you have taken as many actions as the user lets you take at once. Tell them how \
                       far you came.";

/// An action of a call, on its way.
pub(super) struct Going {
    line: String,
    action: Action,
    /// The control it names by its number.
    numbered: Option<Want>,
    /// The reply it is read as.
    run: Box<Run>,
    /// It is known where it lands.
    lands: bool,
    /// It is sent, and its hand has done with it; what comes of it may still be waited for.
    done: bool,
    /// How many of the actions it set off the call has among its own.
    told: usize,
}

impl Going {
    /// The action was sent, and not only the scroll that brings its control into view.
    fn sent(&self) -> bool {
        self.run.cmds.iter().any(|cmd| cmd.line == self.line)
    }

    /// Why the line is not run, as the call's answer tells it; `None` for one that was sent.
    pub(super) fn not_run(&self, why: &str) -> Option<String> {
        (!self.sent()).then(|| format!("`{}` -> not run: {why}", self.line))
    }

    pub(super) fn line(&self) -> &str {
        &self.line
    }

    /// What it set off since this was last asked, each by its id and line.
    fn set_off(&mut self) -> Vec<(String, String)> {
        let new = self.run.cmds[self.told..].iter();
        let ids = new.filter_map(|cmd| match &cmd.what {
            What::Action(id) => Some((id.clone(), cmd.line.clone())),
            _ => None,
        });
        let ids = ids.collect();
        self.told = self.run.cmds.len();
        ids
    }
}

impl LiveMode {
    /// The action of a call that is read as the reply `id`.
    pub(in crate::session) fn reading(&mut self, id: u64) -> Option<&mut Run> {
        let calls = self.on.iter_mut().flat_map(|on| &mut on.calls);
        let going = calls.filter_map(|call| match &mut call.state {
            CallState::Locating(going) | CallState::Waiting { going, .. } => Some(going),
            _ => None,
        });
        let mut runs = going.flatten().map(|one| &mut *one.run);
        runs.find(|run| run.call.id == id)
    }
}

impl Session {
    /// What a line of `call`, decided on `on`, is read as.
    pub(super) fn live_run(&mut self, call: &Pending, on: Basis) -> Run {
        let agent = self.live_mode.agent.expect("Live is on");
        self.live_mode.lines += 1;
        let of = Call {
            reply_id: call.reply_id.clone(),
            // In conversation it is for none, whatever task there was last.
            task: match call.for_work {
                true => self.task.as_ref().expect("it works for one").id,
                false => 0,
            },
            // The numbers of requests go up from 1. This is no request.
            ..self.call(agent, u64::MAX - self.live_mode.lines)
        };
        Run {
            lines: None,
            work: call.for_work.then_some(self.work),
            ..Self::run_on(on, of, None, String::new(), true)
        }
    }

    /// An action of `call`, decided on `basis`.
    fn live_going(&mut self, call: &Pending, basis: Basis, plan: Planned) -> Going {
        let (numbered, on) = match plan.numbered {
            Some((want, newest)) => (Some(want), newest),
            None => (None, basis),
        };
        let mut run = self.live_run(call, on);
        run.confirm = plan.confirm;
        Going {
            line: plan.line,
            action: plan.action,
            numbered,
            run: Box::new(run),
            lands: false,
            done: false,
            told: 0,
        }
    }

    /// The call's actions begin on their way.
    pub(super) fn live_goes(&mut self, mut call: Pending, basis: Basis, planned: Vec<Planned>) {
        if !call.for_work {
            let lines: Vec<&str> = planned.iter().map(|plan| plan.line.as_str()).collect();
            self.operates(By::Live, &lines.join("; "));
        }
        // As many as there are: the last one gets the frame itself, and not a copy.
        let on = std::iter::repeat_n(basis, planned.len());
        let planned = planned.into_iter().zip(on);
        let going = planned.map(|(plan, basis)| self.live_going(&call, basis, plan));
        call.state = CallState::Locating(going.collect());
        self.live_lands(call);
    }

    /// Finds where the call's actions land, all at once; they wait for the right to act once
    /// every one is found, and none runs when one is not.
    fn live_lands(&mut self, mut call: Pending) {
        let agent = self.live_mode.agent.expect("Live is on");
        let state = std::mem::replace(&mut call.state, CallState::Sent(Vec::new()));
        let CallState::Locating(mut going) = state else {
            unreachable!("the caller saw it");
        };
        for k in 0..going.len() {
            let one = &mut going[k];
            if one.lands {
                continue;
            }
            let found = self.lands(
                agent,
                &mut one.run,
                &one.line,
                call.arrived,
                &one.action,
                &one.numbered,
            );
            match found {
                Poll::Pending => {}
                Poll::Ready(Ok(())) => one.lands = true,
                Poll::Ready(Err(Refused(why))) => {
                    let name = acts_on(&one.line).unwrap_or_default();
                    let missed = one.run.missed.take();
                    let refusal = Refusal {
                        line: Some(one.line.clone()),
                        user: missed.map_or(why.as_str().into(), |missed| missed.for_user(&name)),
                        model: why,
                    };
                    self.live_drop_going(&going);
                    return self.live_refuse(&call, refusal);
                }
            }
        }
        call.state = match going.iter().all(|one| one.lands) {
            true => CallState::Waiting {
                going,
                sent: Vec::new(),
            },
            false => CallState::Locating(going),
        };
        let on = self.live_mode.on.as_mut().expect("Live is on");
        on.calls.push(call);
    }

    /// Goes on with the calls whose places are still being found, and ends those whose work is
    /// another by now.
    pub(super) fn live_locating(&mut self) {
        let work = self.work;
        let calls = self.live_mode.on.iter_mut().flat_map(|on| {
            on.calls.extract_if(.., |call| match &call.state {
                CallState::Locating(_) => true,
                CallState::Waiting { going, .. } => outlived(going, work),
                _ => false,
            })
        });
        for call in calls.collect::<Vec<_>>() {
            match &call.state {
                CallState::Locating(going) if !outlived(going, work) => self.live_lands(call),
                _ => {
                    self.live_take_back(&call);
                    self.live_ends_here(call, OUTLIVED);
                }
            }
            if !self.live_mode.is_on() {
                return;
            }
        }
    }

    /// Sends the actions of the calls that wait for the right to act, which is held now, as far
    /// as the hand lets them go.
    pub(super) fn live_sends(&mut self) {
        let on = self.live_mode.on.as_mut().expect("the caller saw it");
        let mut sending = Vec::new();
        for call in &mut on.calls {
            if let CallState::Waiting { going, sent, .. } = &mut call.state {
                let (going, sent) = (std::mem::take(going), std::mem::take(sent));
                call.state = CallState::Sent(Vec::new());
                sending.push((
                    call.reply_id.clone(),
                    call.arrived,
                    call.for_work,
                    going,
                    sent,
                ));
            }
        }
        for (reply_id, arrived, for_work, mut going, mut sent) in sending {
            let agent = self.live_mode.agent.expect("Live is on");
            let before = sent.len();
            let (_, token) = self.agents[agent].mind.mail.take();
            let did = self.live_sends_of(for_work, arrived, &mut going, &mut sent);
            let notes = self.agents[agent].mind.mail.since(token);
            if sent.len() > before {
                self.live_moved_on();
            }
            // A pause does nothing to the screen.
            let acts = |(id, _): &(String, String)| {
                let track = self.world.actions.get(id);
                track.is_some_and(|track| !matches!(track.action, Action::Wait { .. }))
            };
            if !for_work
                && !sent[..before].iter().any(acts)
                && sent[before..].iter().any(acts)
                && let Some(on) = self.live_mode.on.as_mut()
            {
                on.own.acted += 1;
            }
            if let Some(task) = self.task.as_ref().map(|task| task.id)
                && for_work
                && before == 0
                && !sent.is_empty()
            {
                self.has_had_a_round(task);
            }
            // The call may have been ended with its work.
            let on = self.live_mode.on.as_mut();
            let call = on.and_then(|on| on.calls.iter_mut().find(|call| call.reply_id == reply_id));
            let Some(call) = call else {
                self.live_drop_going(&going);
                continue;
            };
            match did {
                Poll::Pending => {
                    call.unsent.extend(notes);
                    call.state = CallState::Waiting { going, sent };
                }
                Poll::Ready(Ok(())) => {
                    call.unsent.extend(notes);
                    let why = "the one before it did not run, or nothing changed after it.";
                    let left = going.iter().filter_map(|one| one.not_run(why));
                    call.unsent.extend(left);
                    call.state = CallState::Sent(sent);
                }
                Poll::Ready(Err(Refused(why))) => {
                    self.live_drop_going(&going);
                    self.live_resolve(&reply_id, format!("No further action sent: {why}"));
                    if for_work && sent.is_empty() {
                        self.live_came_to_nothing("took no action");
                    }
                }
            }
        }
        if self.live_acts() && self.live_over_the_most() {
            self.stop_at_most_actions();
        } else if self.live_acts() && self.live_wants_a_round() {
            self.may_have_a_round();
        }
    }

    /// Sends what a call has `going`, one after another; what they set off is added to `sent`.
    /// What is left of `going` when it is ready is not sent.
    fn live_sends_of(
        &mut self,
        for_work: bool,
        arrived: Instant,
        going: &mut VecDeque<Going>,
        sent: &mut Vec<(String, String)>,
    ) -> Poll<Result<(), Refused>> {
        let agent = self.live_mode.agent.expect("Live is on");
        while let Some(one) = going.front_mut() {
            if !one.done {
                // It would be one too many: the task ends with it.
                if for_work && !one.sent() && self.at_most_actions() {
                    return Poll::Pending;
                }
                // The user asked for no more than it may take at once: the rest is not sent.
                if !for_work && !one.sent() && self.live_is_at_most() {
                    for note in going.iter().filter_map(|one| one.not_run(AT_MOST)) {
                        self.tell(Whom::Agent(agent), note);
                    }
                    self.live_drop_going(going);
                    going.clear();
                    break;
                }
                // The call's first action makes it a round.
                if for_work && !one.sent() && sent.is_empty() && !self.has_a_round_left() {
                    return Poll::Pending;
                }
                let action = one.action.clone();
                let numbered = one.numbered.clone();
                let did = self.goes(agent, &mut one.run, &one.line, arrived, action, numbered);
                sent.extend(one.set_off());
                if let Flow::Stop(Cut::NotRun) = ready!(did)? {
                    one.run.stopped = Some(Cut::NotRun);
                }
                one.done = true;
            }
            if self.awaits_effect(&mut one.run) {
                return Poll::Pending;
            }
            let stopped = one.run.stopped.is_some();
            going.pop_front();
            if stopped {
                break;
            }
        }
        Poll::Ready(Ok(()))
    }

    /// Whether what it does in conversation has taken as many actions as it may.
    fn live_is_at_most(&mut self) -> bool {
        let now = self.operation.as_ref().map(|now| now.id);
        now.is_some_and(|id| self.operation_is_at_most(id))
    }

    /// Whether something it does in conversation, itself or its policy, is under way.
    pub(in crate::session) fn live_does_something(&self) -> bool {
        let mut calls = self.live_mode.on.iter().flat_map(|on| &on.calls);
        let acts = calls.any(|call| {
            let acts = matches!(
                call.state,
                CallState::Locating(_) | CallState::Waiting { .. } | CallState::Sent(_)
            );
            acts && !call.for_work
        });
        acts || self.own_policy().is_some()
    }

    /// Whether a call of its has an action to send or on its way.
    pub(in crate::session) fn live_is_at_it(&self) -> bool {
        let mut calls = self.live_mode.on.iter().flat_map(|on| &on.calls);
        calls.any(|call| match &call.state {
            CallState::Waiting { .. } => true,
            CallState::Sent(actions) => actions.iter().any(|(id, _)| self.is_on_its_way(id)),
            _ => false,
        })
    }

    /// Whether a call for its work waits with all its actions.
    fn live_wants_a_round(&self) -> bool {
        let mut calls = self.live_mode.on.iter().flat_map(|on| &on.calls);
        calls.any(|call| match &call.state {
            CallState::Waiting { going, sent, .. } => {
                call.for_work && sent.is_empty() && going.front().is_some_and(|one| !one.sent())
            }
            _ => false,
        })
    }

    /// Whether a call for its work holds an action more than the task may take.
    fn live_over_the_most(&self) -> bool {
        let mut calls = self.live_mode.on.iter().flat_map(|on| &on.calls);
        self.at_most_actions()
            && calls.any(|call| match &call.state {
                CallState::Waiting { going, .. } => going.front().is_some_and(|one| !one.sent()),
                _ => false,
            })
    }

    /// What is still found out for these actions is not wanted any more.
    pub(super) fn live_drop_going(&mut self, going: &VecDeque<Going>) {
        for one in going {
            if let Some((_, Locate::Later(id))) = &one.run.located {
                self.locate_drop(*id);
            }
            if let Some((id, _)) = one.run.revealing.as_ref().and_then(|on| on.again) {
                self.locate_drop(id);
            }
            self.replaced.forget_line(one.run.call.id);
        }
    }
}

/// Whether the work these actions were decided for is another now, or over.
fn outlived(going: &VecDeque<Going>, work: crate::cx::Work) -> bool {
    let of = going.front().and_then(|one| one.run.work);
    of.is_some_and(|of| of != work)
}
