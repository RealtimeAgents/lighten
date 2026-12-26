//! Deliberate, revocable waits. Frame heartbeats supply the clock and a fresh observation
//! together, so a delayed capture never turns a timer into permission to act on an old image.
//! A wait for something to show, with a judge that says when, is `awaited.rs`.
//!
//! A place may keep changing by itself, as a countdown does: each second would wake the model, for
//! a request that finds nothing new. It is woken by it once and told; from then on by whatever else
//! changes there, or comes to rest ([`crate::session::screen::changes::Changes::news`]).

use std::time::Duration;

use ra_commands::Space;
use ra_protocol::Rect;
use ra_words::{Wording, say};
use serde_json::json;
use tokio::time::Instant;

use super::awaited::{self, Awaits};
use crate::session::request::tell::Whom;
use crate::session::{Cut, Flow, Run, Session, TaskState, What};

pub(in crate::session) const ACTOR: &str = "
To wait for what is yet to come, bring the list up to date and write `watch SECONDS [X Y W H]` as the
last line of a reply without actions. You let go of the mouse and the keyboard, and are asked again
after SECONDS (1 to 86400), or as soon as that region of the screen changes: choose a small one
around the signal. Do not repeat what is done. The time counts against the task's limit.
";

/// Told once, when the model is woken by a place that goes on changing.
const KEEPS_CHANGING: &str = "Part of the watched region keeps changing by itself, as a clock \
                              does. That alone wakes you no more: in your next watch over it only \
                              another change there does, or that it has come to rest. Give the \
                              watch the time after which you want to look in any case.";

fn condition(line: &str, space: &Space) -> Result<(Duration, Option<Rect>), String> {
    let mut words = line.split_whitespace().skip(1);
    let seconds = words
        .next()
        .and_then(|n| n.parse::<u64>().ok())
        .filter(|n| (1..=86400).contains(n))
        .ok_or("watch takes 1 to 86400 whole seconds")?;
    let region: Vec<_> = words.collect();
    let region = if region.is_empty() {
        None
    } else {
        Some(space.region(&region).map_err(|e| e.0)?)
    };
    Ok((Duration::from_secs(seconds), region))
}

impl Session {
    pub(in crate::session) fn watching(&self) -> bool {
        matches!(
            self.task.as_ref().map(|t| t.state),
            Some(TaskState::Watching { .. })
        )
    }

    pub(in crate::session) fn watch(&mut self, i: usize, run: &mut Run, line: &str) -> Flow {
        let works = run.acting
            && i == self.actor
            && (self.task.as_ref()).is_some_and(|t| t.state == TaskState::Running);
        let (watch, what) = match self.judge {
            Some(_) => awaited::split(line),
            None => (line, None),
        };
        // It begins no wait, so it may stand beside anything.
        if let Some(what) = what.filter(|_| works && watch.split_whitespace().nth(1) == Some("0")) {
            return self.unwatch(run, line, what);
        }
        if !works || run.acts != 0 || !run.looks.is_empty() || run.confirm.is_some() {
            return self.done(run, line, What::Bad("only the agent that holds the right to act may watch, in a reply without actions, close-ups or confirmations".into()), Flow::Stop(Cut::Parse));
        }
        let condition = condition(watch, &run.call.space);
        if let Some(what) = what {
            return self.prepare(run, line, condition, what);
        }
        let (duration, region) = match condition {
            Ok(c) => c,
            Err(error) => return self.done(run, line, What::Bad(error), Flow::Stop(Cut::Parse)),
        };
        let (now, seen) = (Instant::now(), run.frame_received);
        let news = region.filter(|region| self.world.changes.news(*region, seen, now));
        if let Some(region) = news {
            run.progress = true;
            run.noted = true;
            let why = say!("why.region_meanwhile");
            self.wake_by_change(&why, region, now);
        } else {
            self.arm(run, Some((duration, region)));
        }
        self.done(run, line, What::Fine, Flow::Stop(Cut::Ended))
    }

    /// The task waits from now on, as the reply `run` says: for so long and for a change of a
    /// region with a `plain` watch, and for whatever it waits for to show, until the first of
    /// their times is over.
    pub(super) fn arm(&mut self, run: &mut Run, plain: Option<(Duration, Option<Rect>)>) {
        run.progress = true;
        run.noted = true;
        let task = self.task.as_mut().unwrap();
        let ends = plain.map(|(duration, _)| Instant::now() + duration);
        let until = ends.into_iter().chain(task.awaits.first_over()).min();
        task.state = TaskState::Watching {
            until: until.expect("it waits for something"),
            region: plain.and_then(|(_, region)| Some((region?, run.frame_received))),
        };
        if let Some((duration, region)) = plain {
            self.record(
                json!({"kind":"watch", "event":"armed", "task":run.call.task,
                "seconds":duration.as_secs(), "region":region}),
            );
        }
    }

    pub(in crate::session) fn watch_frame(&mut self, now: Instant) {
        let Some(TaskState::Watching { until, region }) = self.task.as_ref().map(|t| t.state)
        else {
            return;
        };
        if !self.rules().waits_long {
            let why = say!("why.persistent_off_wait");
            self.wake_watch(&why, |_| true);
        } else if now >= until {
            let why = self.time_is_over(now);
            self.wake_watch(&why, |awaits| awaits.is_late(now));
        } else if let Some((region, seen)) = region
            && self.world.changes.news(region, seen, now)
        {
            self.wake_by_change(&say!("why.region"), region, now);
        }
    }

    /// The task waits no longer, as something changed in `region`.
    fn wake_by_change(&mut self, reason: &Wording, region: Rect, now: Instant) {
        self.wake_watch(reason, |_| false);
        if self.world.changes.tell(region, now) {
            let id = self.task.as_ref().unwrap().id;
            self.record(
                json!({"kind":"watch", "event":"keeps_changing", "task":id, "region":region}),
            );
            self.tell(Whom::Acts, KEEPS_CHANGING);
        }
    }

    /// The task waits no longer, for `reason`, which its model is told. Those of what was to show
    /// that `which` names are over with it.
    pub(in crate::session) fn wake_watch(
        &mut self,
        reason: &Wording,
        which: impl Fn(&Awaits) -> bool,
    ) {
        self.watches_over(reason, which);
        let seconds = self.watch_over();
        let id = self.task.as_ref().unwrap().id;
        self.agents[self.actor].mind.came = true;
        let note = format!("After {seconds}s on this task, {reason}. Check the current screen.");
        self.tell(Whom::Acts, note);
        self.record(json!({"kind":"watch", "event":"wake", "task":id, "reason": reason, "elapsed_s":seconds}));
    }

    /// The task waits no longer: returns how many seconds it has run.
    pub(in crate::session) fn watch_over(&mut self) -> u64 {
        let task = self.task.as_mut().unwrap();
        task.state = TaskState::Running;
        let seconds = (Instant::now() - task.began)
            .saturating_sub(task.waited)
            .as_secs();
        self.reset_after_wait();
        seconds
    }
}
