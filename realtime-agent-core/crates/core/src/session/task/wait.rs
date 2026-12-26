//! `wait MS still` and `wait MS for TEXT`: the agent that acts looks again once the screen has
//! stopped changing or the text shows, or once MS have passed, with no model call in between. A
//! model that cannot tell when a download, an export or a page load is over would otherwise ask
//! again and again, each look a request and seconds; or write `wait MS` and look too late.
//!
//! The wait is the reply's last line: what comes after it is not read, but for the commands
//! prepared with a watch (`awaited.rs`). Its condition is looked for once the reply's actions are
//! at rest, and its limit counts from the line; from when they are at rest for the commands
//! prepared, which end with a wait that did not come true. What the user says ends it at once.
//!
//! A model writes TEXT as it expects it, and a button often says less: it waits for "Skip ad" and "Skip"
//! comes. A control that came while it waited, and whose name is part of TEXT, ends the wait too: the
//! model looks, and may wait on. For the commands prepared it does not: they go on only when TEXT shows.
//!
//! `still` is about what the actions set off: a place that kept changing by itself before them, a
//! clock or a video, does not count. One that began with them does, and a page that plays a video
//! never rests: such a wait is over after a few seconds whatever the model wrote
//! ([`crate::WaitStillConfig`]), and the model sees for itself whether to wait on.

use std::collections::HashSet;
use std::time::Duration;

use ra_commands::Until;
use ra_protocol::words::has_as_words;
use serde_json::json;
use tokio::time::Instant;

use crate::session::request::tell::Whom;
use crate::session::{Cut, Flow, Run, Session, Timer, What};

pub(in crate::session) struct Waiting {
    pub(in crate::session) line: String,
    until: Until,
    began: Instant,
    length: Duration,
    /// Not known yet while it counts from the end of actions that are not at rest.
    limit: Option<Instant>,
    /// The names of the controls that were there when it began, or once they were known.
    before: Option<HashSet<String>>,
}

impl Waiting {
    pub(in crate::session) fn for_job(&self) -> bool {
        matches!(self.until, Until::JobOver(_))
    }
}

impl Session {
    pub(in crate::session) fn wait_until(
        &mut self,
        i: usize,
        run: &mut Run,
        line: &str,
        ms: u32,
        until: Until,
    ) -> Flow {
        let ms = match until {
            Until::Still => ms.min(self.config.wait_still.limit_ms),
            _ => ms,
        };
        let (now, length) = (Instant::now(), Duration::from_millis(u64::from(ms)));
        let goes_on = run.was_prepared() && !run.backlog.is_empty();
        self.agents[i].mind.waiting = Some(Waiting {
            line: line.to_string(),
            until,
            began: now,
            length,
            limit: (!goes_on).then(|| now + length),
            before: self.names_now(),
        });
        self.after(length, Timer::Tick);
        self.record(json!({
            "kind": "wait", "event": "begin", "task": run.call.task,
            "agent": self.agents[i].config.name, "reply_id": run.call.reply_id, "line": line,
        }));
        run.progress = true;
        let flow = match goes_on {
            true => Flow::Continue,
            false => Flow::Stop(Cut::Ended),
        };
        self.done(run, line, What::Fine, flow)
    }

    /// Ends each wait whose condition holds, whose limit has passed, or that the user's words
    /// cut short: its agent is told which with its next look.
    pub(in crate::session) fn waits_over(&mut self) {
        let now = Instant::now();
        let quiet = Duration::from_millis(u64::from(self.config.wait_still.quiet_ms));
        for i in 0..self.agents.len() {
            let Some(waiting) = &self.agents[i].mind.waiting else {
                continue;
            };
            let Some(task) = self.task.as_ref() else {
                self.agents[i].mind.waiting = None;
                continue;
            };
            let agent = &self.agents[i];
            // The commands prepared that stand at the wait.
            let held = agent.mind.run.as_ref().filter(|run| run.was_prepared());
            let cmds = match held {
                Some(run) => &run.cmds[..],
                None => agent.mind.last.as_ref().map_or(&[][..], |last| &last.cmds),
            };
            // The reply's actions are over and the screen came to rest after them.
            let at_rest = cmds.iter().all(|cmd| match &cmd.what {
                What::Action(id) => self.world.actions.get(id).is_none_or(|track| !track.open()),
                _ => true,
            });
            let after = format!("{:.1} s", (now - waiting.began).as_secs_f64());
            let length = waiting.length;
            let limit = waiting.limit.or(at_rest.then(|| now + length));
            let out = limit.is_some_and(|limit| now >= limit);
            // A wait hardly longer than the quiet it looks for can still tell at its end whether
            // the screen stopped.
            let still = match out {
                true => quiet.min(length / 2),
                false => quiet,
            };
            let changed = self.world.changes.last_change_since_acted();
            let said = task.user.len() > agent.mind.seen_user;
            let holds = !said && at_rest && self.holds_now(&waiting.until, now, still);
            let part = (held.is_none() && at_rest)
                .then(|| self.part_came(waiting))
                .flatten();
            let outcome = if said {
                Some(format!("cut short after {after}: the user said something"))
            } else if holds {
                Some(match &waiting.until {
                    Until::Still if self.world.changes.last_change() > Some(now - still) => {
                        format!(
                            "the screen stopped changing after {after}, but for what was \
                             changing before your actions"
                        )
                    }
                    Until::Still => format!("the screen stopped changing after {after}"),
                    Until::Shows(text) => format!("`{text}` shows, after {after}"),
                    Until::JobOver(job) => format!("job {job} is over, after {after}"),
                })
            } else if let (Some(name), Until::Shows(text)) = (part, &waiting.until) {
                Some(format!(
                    "`{name}` came up after {after}; `{text}` itself does not show"
                ))
            } else if out {
                let limit = length.as_secs_f64();
                Some(match &waiting.until {
                    Until::Still if !at_rest => {
                        format!("your actions were not over after {limit:.1} s")
                    }
                    Until::Still => format!("the screen was still changing after {limit:.1} s"),
                    Until::Shows(text) => format!("`{text}` did not show in {limit:.1} s"),
                    Until::JobOver(job) => format!("job {job} goes on after {limit:.1} s"),
                })
            } else {
                // `still` is decided by the clock as much as by frames: look again when it may
                // hold.
                if let (true, Until::Still, Some(changed)) = (at_rest, &waiting.until, changed) {
                    self.after(
                        (changed + quiet).saturating_duration_since(now),
                        Timer::Tick,
                    );
                }
                if waiting.limit.is_none() && at_rest {
                    self.after(length, Timer::Tick);
                }
                None
            };
            let held = held.map(|run| {
                let left = run.backlog.iter().map(|(line, ..)| format!("`{line}`"));
                left.collect::<Vec<_>>().join(", ")
            });
            let names = waiting.before.is_none().then(|| self.names_now()).flatten();
            let agent = &mut self.agents[i];
            let Some(outcome) = outcome else {
                let waiting = agent.mind.waiting.as_mut().expect("seen above");
                waiting.limit = limit;
                waiting.before = waiting.before.take().or(names);
                continue;
            };
            let waiting = agent.mind.waiting.take().expect("seen above");
            let mut note = format!("Your `{}` -> {outcome}.", waiting.line);
            if let (Some(left), false) = (&held, holds) {
                note.push_str(&format!(
                    " The lines after it were not carried out: {left}."
                ));
            }
            (agent.mind.thought).has_waited(&waiting.line, &outcome, &note);
            self.tell(Whom::Agent(i), note);
            self.record(json!({
                "kind": "wait", "event": "over", "agent": self.agents[i].config.name,
                "line": waiting.line, "outcome": outcome,
                "waited_ms": (now - waiting.began).as_millis() as u64,
            }));
            if held.is_some() {
                if holds {
                    self.go_on(i);
                    continue;
                }
                self.stop_run(i, Cut::Ended);
            }
            // It looks at once, at the newest frame: no newer one may come while the screen rests. Not
            // while an action of its waits for the user's word: there is nothing to decide till then.
            if said || self.asked_about().is_none() {
                self.agents[i].mind.wakes();
            }
        }
    }

    /// Whether what a wait waits for holds on the newest frame.
    /// `still`: how long nothing may have changed.
    /// The names of the controls in front; none while they are not known.
    fn names_now(&self) -> Option<HashSet<String>> {
        let elements = self.world.frame.as_ref()?.meta.elements.as_ref()?;
        Some(
            (elements.items.iter())
                .filter_map(|element| element.name.clone())
                .collect(),
        )
    }

    /// The name of a control that came since the wait for a text began and is part of that text.
    fn part_came<'a>(&'a self, waiting: &Waiting) -> Option<&'a str> {
        let (Until::Shows(text), Some(before)) = (&waiting.until, &waiting.before) else {
            return None;
        };
        let elements = self.world.frame.as_ref()?.meta.elements.as_ref()?;
        let mut names = (elements.items.iter()).filter_map(|element| element.name.as_deref());
        // One letter is in nearly everything.
        names.find(|name| {
            name.chars().nth(1).is_some() && !before.contains(*name) && has_as_words(text, name)
        })
    }

    /// Whether what is waited for is so now.
    fn holds_now(&self, until: &Until, now: Instant, still: Duration) -> bool {
        match until {
            Until::Still => (self.world.changes)
                .last_change_since_acted()
                .is_none_or(|changed| now - changed >= still),
            Until::JobOver(job) => self.job_is_over(*job),
            Until::Shows(text) => {
                let Some(frame) = &self.world.frame else {
                    return false;
                };
                let wanted = text.to_lowercase();
                let has = |shown: &str| shown.to_lowercase().contains(&wanted);
                let title = frame
                    .meta
                    .frontmost
                    .as_ref()
                    .and_then(|front| front.window.as_ref()?.title.as_deref());
                title.is_some_and(has)
                    || frame.meta.elements.as_ref().is_some_and(|elements| {
                        elements.items.iter().any(|element| {
                            element.name.as_deref().is_some_and(has)
                                || element.value.as_deref().is_some_and(has)
                        })
                    })
            }
        }
    }
}
