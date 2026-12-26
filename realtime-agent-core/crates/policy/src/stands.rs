//! Where a policy stands, for whoever looks on: what it did and said since a time, how well it
//! does by its own measure, whether its ticks fail, and what it holds. Facts only: what to make
//! of them is the reader's.

use std::collections::BTreeMap;

use bytes::Bytes;
use ra_protocol::{Micros, ReceiptStatus, Rect};
use serde::Serialize;
use serde_json::{Value, json};

use crate::Engine;
use crate::act::Sent;
use crate::ledger::Standing;
use crate::rounds::Round;
use crate::worth::Worth;

/// A policy under way. Every time is on the shell's clock.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Stands {
    /// Its number: 0 while there is no policy.
    pub revision: u64,
    /// The first revision with this very source: one gone back to is no other ([`Round::by`]).
    pub same_as: u64,
    /// As its writer gave it, patches put in; the tools it calls are not in it.
    pub source: String,
    pub state: Value,
    /// It does not tick until [`Engine::release`].
    pub held: bool,
    /// Its actions that something was heard of since then, the oldest first; the last hundreds of
    /// them.
    pub did: Vec<Acted>,
    /// What it said since then, the oldest first.
    pub said: Vec<Said>,
    /// The last one its tick returned under this revision.
    pub score: Option<f64>,
    /// How each revision did that returned one, in their order.
    pub tried: Vec<Tried>,
    /// The rounds that are over, the end of the last three with them.
    pub rounds: Vec<Round>,
    /// What each revision that played one is worth, by all of them together; by its first number
    /// ([`Round::by`]).
    pub worth: BTreeMap<u64, Worth>,
    /// From the frame an action was decided on to its reaching the app, over the last hundred: the
    /// median, and what one in ten goes over, in ms.
    pub lag_ms: Option<(u64, u64)>,
    /// Its ticks since then; `None` when there was none.
    pub ticks: Option<Ticks>,
    pub failing: Option<Failing>,
    /// The steps that must not happen twice and how each stands, in words; empty without any.
    pub transactions: String,
    /// What its last look at the screen read, in words.
    pub facts: String,
}

/// An action of the policy's, or one it asked for that the engine did not send.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Acted {
    /// `name: click 10 20`; the name alone when what it asked for could not be read.
    pub line: String,
    /// `sent`, or the last receipt's status, or `not sent`.
    pub status: String,
    /// Why it was not carried out.
    pub reason: Option<String>,
    /// How often in a row. One asked for again on every frame and not sent is told once for all.
    pub times: u32,
    /// When it was last heard of.
    pub at_us: Micros,
}

/// How a revision did by the policy's own measure. A score often counts up within one game: what
/// a revision did is the way from `began` to `best`, in the time it had.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Tried {
    pub revision: u64,
    /// The score when it went in, or the first it returned.
    pub began: f64,
    /// The highest while it ran.
    pub best: f64,
    /// How long it ran; the time it was held does not count.
    pub ran_us: Micros,
}

/// What a policy had before it in one tick: the frame, and the part of it that it read.
#[derive(Debug, Clone, PartialEq)]
pub struct Saw {
    pub jpeg: Bytes,
    pub part: Rect,
}

/// Words of the policy for whoever looks on.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Said {
    pub text: String,
    /// How often it said the same.
    pub times: u32,
    /// When it did first.
    pub at_us: Micros,
    /// What it saw when it said so first: whoever looks on later sees another screen.
    #[serde(skip)]
    pub saw: Option<Saw>,
}

/// How its ticks went. On a slow computer, or with too much to work out, many run out of time: on
/// those frames it did nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Ticks {
    pub all: u32,
    /// Why ticks came to nothing, and how many for that reason, the most frequent first.
    pub lost: Vec<(String, u32)>,
    /// How long one took: the median, and what one in ten goes over; and how long one may take.
    pub took_ms: (u64, u64),
    pub most_ms: u64,
}

/// One tick, for [`Ticks`].
pub(crate) struct Ticked {
    pub at_us: Micros,
    pub took_us: Micros,
    pub lost: Option<String>,
}

/// Ticks that come to nothing: they throw, run too long or return what is no tick's result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Failing {
    /// Of the last one that failed.
    pub why: String,
    pub times: u32,
    pub since_us: Micros,
}

impl Engine {
    /// Where the policy stands, and what it did and said since `since_us`.
    pub fn stands(&self, since_us: Micros) -> Stands {
        let mut did: Vec<Acted> = self
            .world
            .sent
            .iter()
            .filter(|sent| sent.heard_us >= since_us)
            .map(|sent| Acted {
                line: format!("{}: {}", sent.name, sent.line),
                status: sent.status_word(),
                reason: sent.why(),
                times: 1,
                at_us: sent.heard_us,
            })
            .chain(
                self.not_sent
                    .iter()
                    .filter(|acted| acted.at_us >= since_us)
                    .cloned(),
            )
            .collect();
        did.sort_by_key(|acted| acted.at_us);
        did.dedup_by(|next, acted| {
            let same = (&next.line, &next.status, &next.reason)
                == (&acted.line, &acted.status, &acted.reason);
            if same {
                acted.times += next.times;
                acted.at_us = next.at_us;
            }
            same
        });
        Stands {
            revision: self.revision(),
            same_as: self.same_as,
            source: self.source().unwrap_or_default().to_string(),
            state: self.state.clone(),
            held: self.on_hold,
            did,
            said: self
                .said
                .iter()
                .filter(|words| words.last_us >= since_us)
                .map(|words| words.said.clone())
                .collect(),
            score: self.score,
            tried: (self.turns.iter())
                .filter_map(|turn| {
                    let (began, best) = (turn.began?, turn.best?);
                    Some(Tried {
                        revision: turn.revision,
                        began,
                        best,
                        ran_us: turn.ran_us,
                    })
                })
                .collect(),
            rounds: self.rounds.over.iter().cloned().collect(),
            worth: self.worth(),
            lag_ms: self.lag_ms(),
            ticks: self.ticks_since(since_us),
            failing: self.failing.as_ref().map(|failing| failing.fact.clone()),
            transactions: self.transactions(),
            facts: self.world.facts.told(&self.read, self.world.now_us),
        }
    }

    fn ticks_since(&self, since_us: Micros) -> Option<Ticks> {
        let ticks = || self.ticked.iter().filter(|tick| tick.at_us >= since_us);
        let mut took: Vec<Micros> = ticks().map(|tick| tick.took_us).collect();
        took.sort_unstable();
        let at = |tenths: usize| took[took.len() * tenths / 10] / 1000;
        let mut lost: Vec<(String, u32)> = Vec::new();
        for why in ticks().filter_map(|tick| tick.lost.as_ref()) {
            match lost.iter_mut().find(|(known, _)| known == why) {
                Some((_, times)) => *times += 1,
                None => lost.push((why.clone(), 1)),
            }
        }
        lost.sort_by_key(|(_, times)| std::cmp::Reverse(*times));
        (!took.is_empty()).then(|| Ticks {
            all: took.len() as u32,
            lost,
            took_ms: (at(5), at(9)),
            most_ms: self.settings.limits.tick_ms,
        })
    }

    fn lag_ms(&self) -> Option<(u64, u64)> {
        let took = |sent: &Sent| Some(sent.inject_start_us?.saturating_sub(sent.decided_on_us?));
        let last = self.world.sent.iter().rev().filter_map(took).take(100);
        let mut lag: Vec<Micros> = last.collect();
        lag.sort_unstable();
        let at = |tenths: usize| lag[lag.len() * tenths / 10] / 1000;
        (lag.len() >= 5).then(|| (at(5), at(9)))
    }

    /// The task's steps that must not happen twice, in words.
    fn transactions(&self) -> String {
        let entries: Vec<String> = self
            .ledger
            .entries
            .iter()
            .map(|(name, entry)| {
                let in_doubt =
                    matches!(entry.standing, Standing::Uncertain | Standing::Unconfirmed)
                        || self.world.sent.iter().any(|sent| {
                            sent.consequential
                                && sent.name == *name
                                && (sent.uncertain() || sent.unconfirmed())
                        });
                let standing = match entry.standing {
                    Standing::Happened => "happened",
                    Standing::Refused => "the user said no, or did not answer",
                    _ if in_doubt => "may have happened",
                    _ => "not yet",
                };
                format!("{name} {} {standing}", entry.id)
            })
            .collect();
        let mut lines = Vec::new();
        if !entries.is_empty() {
            lines.push(entries.join("; "));
        }
        if self.uncertain() {
            lines.push("A consequential action may have reached the machine and its effect has not shown: nothing consequential runs until it shows; never try it again blindly.".to_string());
        }
        let unanswered: Vec<&str> = self
            .world
            .sent
            .iter()
            .filter(|sent| sent.consequential && !sent.over())
            .map(|sent| sent.name.as_str())
            .collect();
        if !unanswered.is_empty() {
            lines.push(format!(
                "The consequential action {} was sent and no result has come: it may have run. Look at the screen before doing it again.",
                unanswered.join(", ")
            ));
        }
        lines.join("\n")
    }
}

impl crate::act::Sent {
    pub(crate) fn status_word(&self) -> String {
        match self.status {
            None => "sent".to_string(),
            Some(status) => json!(status).as_str().unwrap_or_default().to_string(),
        }
    }

    /// Why it was not carried out, or not to its end: the gate's or the shell's reason.
    pub(crate) fn why(&self) -> Option<String> {
        if matches!(
            self.status,
            None | Some(ReceiptStatus::Applied | ReceiptStatus::Queued)
        ) {
            return None;
        }
        let reason = self.reason.map(|reason| json!(reason));
        let reason = reason.as_ref().and_then(Value::as_str);
        match (reason, &self.detail) {
            (Some(reason), Some(detail)) => Some(format!("{reason}: {detail}")),
            (Some(reason), None) => Some(reason.to_string()),
            (None, detail) => detail.clone(),
        }
    }
}
