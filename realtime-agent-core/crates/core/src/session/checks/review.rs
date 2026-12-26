//! Wait before an action for independent evidence and, optionally, after it for a result.
//! Only the holder has an open proposal. Models never supply a grant or an epoch.
use std::task::Poll;
use std::time::Duration;

use ra_commands::acts_on;
use ra_protocol::{Action, Element, Epoch, Frame, FrameId, Point, ReceiptStatus};
use ra_words::say;
use serde_json::json;
use tokio::time::Instant;

use crate::TaskPhase;
use crate::checks::Rule;
use crate::locate::{Found, elsewhere};
use crate::session::action::effect::Screen;
use crate::session::{Cut, Run, Session, Timer};

pub(in crate::session) struct Proposal {
    pub(in crate::session) owner: String,
    number: u64,
    agent: usize,
    epoch: Epoch,
    basis: Frame,
    locating: bool,
    batch: u64,
    action: Option<Action>,
    /// How its target was found.
    located: Option<Found>,
}

pub(in crate::session) struct Follow {
    pub(in crate::session) owner: String,
    pub(in crate::session) agent: usize,
    epoch: Epoch,
    action_id: String,
    wait: Stage,
    expires: Instant,
}

enum Stage {
    Receipt,
    Answer {
        batch: u64,
        frame: FrameId,
        again: bool,
    },
    Fresh(FrameId),
}

pub(in crate::session) struct Intent<'a> {
    pub agent: usize,
    pub owner: &'a str,
    pub line: &'a str,
    pub action: Option<&'a Action>,
    pub basis: FrameId,
    /// How the action's target was found (`locate.rs`), for the reviewers.
    pub located: Option<&'a Found>,
}

fn goal(session: &Session) -> String {
    session
        .task
        .as_ref()
        .filter(|_| session.live())
        .map_or_else(
            || {
                session
                    .live_request()
                    .unwrap_or_else(|| "Live request. No transcript is available yet.".into())
            },
            |task| {
                std::iter::once(&task.text)
                    .chain(&task.user)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n")
            },
        )
}

fn point_mut(action: &mut Action) -> Option<&mut Point> {
    match action {
        Action::Click { at: Some(p), .. }
        | Action::MouseDown { at: Some(p), .. }
        | Action::MouseUp { at: Some(p), .. }
        | Action::Scroll { at: Some(p), .. }
        | Action::Move { to: p } => Some(p),
        _ => None,
    }
}

/// An old coordinate is not evidence. Accept a moved control only within the very same
/// window and a complete, otherwise unchanged table. All field values (e.g. recipient or
/// amount) count, and two controls with the same name and role are ambiguous.
fn rebound(action: &mut Action, before: &Frame, now: &Frame) -> Result<(), String> {
    let why = "the reviewed target or context can no longer be verified";
    let Some(at) = point_mut(action) else {
        return Err(why.into());
    };
    if before.frontmost != now.frontmost
        || before
            .frontmost
            .as_ref()
            .and_then(|f| f.window.as_ref())
            .is_none()
        || before.geometry != now.geometry
    {
        return Err(why.into());
    }
    let table = |frame: &Frame| frame.fresh_elements().is_some_and(|t| !t.truncated);
    if !table(before) || !table(now) {
        return Err(why.into());
    }
    let old = before.fresh_elements().unwrap();
    let fresh = now.fresh_elements().unwrap();
    let same = |a: &Element, b: &Element| {
        a.enabled == b.enabled && a.name == b.name && a.role == b.role && a.value == b.value
    };
    if old.items.len() != fresh.items.len()
        || !old.items.iter().zip(&fresh.items).all(|(a, b)| same(a, b))
    {
        return Err(why.into());
    }
    let Some(index) = old.index_at(*at) else {
        return Err(why.into());
    };
    let e = &old.items[index];
    if !e.enabled
        || e.name.as_ref().is_none_or(|s| s.trim().is_empty())
        || old
            .items
            .iter()
            .filter(|b| b.name == e.name && b.role == e.role)
            .count()
            != 1
    {
        return Err(why.into());
    }
    let r = fresh.items[index].rect;
    // One that stayed is acted on where the model meant: on a slider the place counts.
    let point = match r == e.rect {
        true => *at,
        false => [r.x + r.w / 2.0, r.y + r.h / 2.0],
    };
    if fresh.index_at(point) != Some(index) {
        return Err(why.into());
    }
    *at = point;
    Ok(())
}

impl Run {
    pub(in crate::session) fn refresh(&mut self, frame: &crate::session::Seen) {
        self.basis = frame.meta.frame_id;
        self.geometry = frame.meta.geometry;
        self.screen = Screen::of(&frame.meta);
        self.frame_received = frame.received;
        self.frame_captured_us = frame.meta.captured_us;
        self.frame_sent_us = frame.sent_us;
    }
}

impl Session {
    pub(in crate::session) fn drop_review(&mut self, owner: &str) {
        self.forget_query(owner);
        if let Some(p) = self.desk.proposal.take_if(|p| p.owner == owner) {
            self.cancel_batch(p.batch);
        }
        if let Some(f) = self.desk.follow.take_if(|f| f.owner == owner)
            && let Stage::Answer { batch, .. } = f.wait
        {
            self.cancel_batch(batch);
        }
    }

    /// Entry is a constant-time lookup in the two compiled paths. Only configured
    /// checks allocate an intent or start work. A blocked line stays at the head.
    pub(in crate::session) fn review(
        &mut self,
        intent: Intent<'_>,
    ) -> Poll<Result<Option<Action>, String>> {
        let Intent {
            agent,
            owner,
            line,
            action,
            basis,
            located,
        } = intent;
        if self.desk.follow.is_some() {
            return Poll::Pending;
        }
        if !self.has_right(agent) || self.over_budget() || self.capture_down.is_some() {
            return Poll::Ready(Err(
                "the right to act, the budget or the screen is not there".into(),
            ));
        }
        let Some(frame) = self.world.frame.as_ref() else {
            return Poll::Ready(Err("no current frame".into()));
        };
        let mut pending = if let Some(p) = self.desk.proposal.take() {
            if p.owner != owner {
                self.desk.proposal = Some(p);
                return Poll::Pending;
            }
            if p.epoch != self.world.epoch || p.agent != agent {
                self.cancel_batch(p.batch);
                return Poll::Ready(Err("the right to act changed during review".into()));
            }
            p
        } else {
            let path = self.path(agent);
            let mut action = action.cloned();
            let pointer = matches!(
                action,
                Some(
                    Action::Click { .. }
                        | Action::Move { .. }
                        | Action::MouseDown { .. }
                        | Action::MouseUp { .. }
                        | Action::Scroll { .. }
                        | Action::Drag { .. }
                )
            );
            let locating = pointer && !path.locate.is_empty();
            if locating && action.as_mut().and_then(point_mut).is_none() {
                return Poll::Ready(Err("this operation needs an explicit single target".into()));
            }
            if !locating && pointer && basis < self.world.picture {
                return Poll::Ready(Err(
                    "the screen changed before review; propose the target again".into(),
                ));
            }
            let description = acts_on(line);
            if locating && description.is_none() {
                return Poll::Ready(Err(
                    "give the target's name in parentheses before the command".into(),
                ));
            }
            if action.is_none() && path.needs_individual_actions() {
                return Poll::Ready(Err(
                    "this team requires individual action checks and cannot install a policy"
                        .into(),
                ));
            }
            if !locating && path.before.is_empty() {
                return Poll::Ready(Ok(action));
            }
            let mut proposal = Proposal {
                agent,
                owner: owner.into(),
                number: self.desk.next(),
                epoch: self.world.epoch,
                basis: frame.meta.clone(),
                locating,
                batch: 0,
                action,
                located: located.cloned(),
            };
            if self.config.checks.as_ref().is_some_and(|p| p.trace) {
                self.record(json!({"kind":"proposal","event":"proposed","proposal":proposal.number,"owner":owner,
                    "actor":self.agents[agent].config.name,"epoch":self.world.epoch,"frame_id":basis}));
            }
            proposal.batch = if locating {
                let target = description.expect("seen above");
                self.ask_group(agent, &self.path(agent).locate.clone(), &target, &[])?
            } else {
                self.audit(&proposal, line, &self.path(agent).before.clone())?
            };
            proposal
        };
        loop {
            let Some(result) = self.take_answer(pending.batch) else {
                self.desk.proposal = Some(pending);
                return Poll::Pending;
            };
            let votes = match result {
                Ok(v) => v,
                Err(e) => {
                    return Poll::Ready(Err(format!(
                        "review did not pass ({}): {}",
                        e.verdict, e.reason
                    )));
                }
            };
            if pending.locating {
                let Some(at) = votes.first().and_then(|v| v.at) else {
                    return Poll::Ready(Err("no unique target".into()));
                };
                let known = (pending.located.as_ref()).and_then(|found| found.control.as_ref());
                let said = acts_on(line).unwrap_or_default();
                let table = pending.basis.fresh_elements();
                let own = &self.config.control_words;
                if let Some(there) = elsewhere(known, &said, at, table, own) {
                    return Poll::Ready(Err(format!("the locating model points at {there}")));
                }
                *point_mut(pending.action.as_mut().unwrap()).unwrap() = at;
                pending.locating = false;
                if !self.path(agent).before.is_empty() {
                    self.refresh_proposal(&mut pending)?;
                    pending.batch = self.audit(&pending, line, &self.path(agent).before.clone())?;
                    continue;
                }
            }
            self.refresh_proposal(&mut pending)?;
            return Poll::Ready(Ok(pending.action));
        }
    }

    fn audit(&mut self, p: &Proposal, line: &str, checks: &[Rule]) -> Result<u64, String> {
        let operation = match &p.action {
            Some(a) => format!("{} {}", acts_on(line).unwrap_or_default(), json!(a)),
            None => line.into(),
        };
        let operation = match &p.located {
            Some(found) => format!("{operation}\nTarget: {}", found.words()),
            None => operation,
        };
        self.ask_group(
            p.agent,
            checks,
            &format!(
                "User request: {}\nProposed operation: {operation}",
                goal(self)
            ),
            &[],
        )
    }

    fn refresh_proposal(&mut self, p: &mut Proposal) -> Result<(), String> {
        let now = &self.world.frame.as_ref().ok_or("no screen")?.meta;
        if now.frame_id == p.basis.frame_id {
            return Ok(());
        }
        if p.basis.frontmost != now.frontmost || p.basis.geometry != now.geometry {
            return Err("the app or window changed during review".into());
        }
        if let Some(action) = &mut p.action
            && (p.basis.frame_id < self.world.picture
                || !crate::session::screen::whole::goes_on(
                    p.basis.fresh_elements(),
                    now.fresh_elements(),
                ))
        {
            rebound(action, &p.basis, now)?;
        }
        let parent = p.number;
        p.number = self.desk.next();
        p.basis = now.clone();
        if self.config.checks.as_ref().is_some_and(|p| p.trace) {
            self.record(
                json!({"kind":"proposal","event":"rebound","proposal":p.number,
                "parent":parent,"frame_id":now.frame_id,"epoch":p.epoch}),
            );
        }
        Ok(())
    }

    pub(in crate::session) fn follow_action(&mut self, agent: usize, owner: &str, action_id: &str) {
        if self.path(agent).after.is_empty() {
            return;
        }
        let delay = Duration::from_secs(60);
        self.after(delay, Timer::Tick);
        self.desk.follow = Some(Follow {
            owner: owner.into(),
            agent,
            epoch: self.world.epoch,
            action_id: action_id.into(),
            wait: Stage::Receipt,
            expires: Instant::now() + delay,
        });
    }

    /// Do not issue another command until a settled action has been checked. An
    /// inconclusive result buys one fresh observation, never another copy of the input.
    pub(in crate::session) fn advance_review(&mut self) {
        let Some(mut f) = self.desk.follow.take() else {
            return;
        };
        match self.follow_result(&mut f) {
            Poll::Pending => self.desk.follow = Some(f),
            Poll::Ready(Ok(())) => {
                if let Some(run) = self.agents[f.agent]
                    .mind
                    .run
                    .as_mut()
                    .filter(|r| r.call.reply_id == f.owner)
                {
                    run.refresh(self.world.frame.as_ref().unwrap());
                }
            }
            Poll::Ready(Err(why)) => {
                let why = say!("end.not_confirmed", why = why);
                if self.agents[f.agent].config.live.is_some() {
                    self.live_resolve(&f.owner, why.into());
                } else if self.rules().tries_again {
                    self.stop_run(f.agent, Cut::NotRun);
                    self.ask_anew(f.agent, why.into());
                } else {
                    self.end_task(TaskPhase::Failed, why);
                }
            }
        }
    }

    fn follow_result(&mut self, f: &mut Follow) -> Poll<Result<(), String>> {
        if f.epoch != self.world.epoch || Instant::now() >= f.expires {
            return Poll::Ready(Err(
                "the right to act went elsewhere, or the look is too old".into(),
            ));
        }
        let Some(frame) = self.world.frame.as_ref() else {
            return Poll::Pending;
        };
        let current = frame.meta.frame_id;
        let Some(track) = self.world.actions.get(&f.action_id) else {
            return Poll::Ready(Err("missing receipt".into()));
        };
        match f.wait {
            Stage::Receipt => {
                if track.open()
                    || track
                        .settled
                        .as_ref()
                        .and_then(|s| s.frame_id)
                        .is_some_and(|id| id > current)
                {
                    return Poll::Pending;
                }
                if !track
                    .fin
                    .as_ref()
                    .is_some_and(|v| v.status == ReceiptStatus::Applied)
                {
                    return Poll::Ready(Err("the operation was not applied".into()));
                }
            }
            Stage::Fresh(previous) if previous >= current => return Poll::Pending,
            Stage::Fresh(_) => {}
            Stage::Answer {
                batch,
                frame,
                again,
            } => {
                let Some(answer) = self.take_answer(batch) else {
                    return Poll::Pending;
                };
                match answer {
                    Ok(_) => return Poll::Ready(Ok(())),
                    Err(e) if e.verdict == "unsure" && !again => {
                        f.wait = Stage::Fresh(frame);
                        if current <= frame {
                            return Poll::Pending;
                        }
                    }
                    Err(e) => return Poll::Ready(Err(format!("{} {}", e.verdict, e.reason))),
                }
            }
        }
        let track = &self.world.actions[&f.action_id];
        let question = format!(
            "User request: {}\nCheck this completed operation: {}\nReceipt: {}",
            goal(self),
            track.line,
            track.outcome().unwrap_or_default()
        );
        let batch = self.ask_group(f.agent, &self.path(f.agent).after.clone(), &question, &[])?;
        f.wait = Stage::Answer {
            batch,
            frame: current,
            again: matches!(f.wait, Stage::Fresh(_)),
        };
        if let Some(result) = self.take_answer(batch) {
            return Poll::Ready(result.map(|_| ()).map_err(|e| e.reason));
        }
        Poll::Pending
    }
}
