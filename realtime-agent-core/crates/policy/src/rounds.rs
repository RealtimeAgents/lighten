//! The rounds of a task that is played again and again, such as the games of a game: which revision
//! played each, how it scored, and how it ended. By the time whoever looks on sees that one was
//! lost, the screen has long gone on; so the last seconds of a round are kept as the policy had
//! them: its frames, the state it held on each, what it did, and when that reached the app. The same
//! end can come from a wrong reading, a poor decision or an action that landed too late, and only
//! these beside each other tell which.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use bytes::Bytes;
use ra_protocol::{Changed, Micros, Rect};
use serde::Serialize;
use serde_json::Value;

use crate::act::Sent;
use crate::facts::around;

/// How much of a round's end is kept, and of how many frames.
const END_US: Micros = 3_600_000;
const MOMENTS: usize = 16;
/// Of its last actions the frames are among them that tell what came of each: the one it was decided on,
/// and those so long after it had reached the app. What ends a round is over within a few frames, and
/// frames at even distances have it between two of them.
const LAST_ACTIONS: usize = 4;
const AFTER_US: [Micros; 3] = [0, 100_000, 200_000];
/// Where anything moved within this time is what the frames are cut to.
const MOVED_US: Micros = 30_000_000;
/// Of how many rounds the end is kept; of the others only what came of them.
const ENDS_KEPT: usize = 3;
const ROUNDS_KEPT: usize = 200;
/// The most characters of a state. A long text or list in it is told by its beginning, so that one
/// does not hide all that comes after it.
const MOST_STATE: usize = 900;
const MOST_TEXT: usize = 80;
const MOST_ITEMS: usize = 24;

/// A round that is over.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Round {
    /// Which one it is, from 1.
    pub number: u64,
    /// The revisions it began and ended with.
    pub from: u64,
    pub to: u64,
    /// The one that played most of it, by the first number it had: one gone back to is the same.
    pub by: u64,
    /// The highest score in it since that fell last, when the policy returns one. Of a policy that
    /// counts on from round to round it is what this one added: else every round would seem better than
    /// the one before.
    pub score: Option<f64>,
    /// The policy was held in it ([`crate::Engine::hold`]) while what it plays went on: what came of it
    /// says nothing of the one that played.
    pub held: bool,
    pub ran_us: Micros,
    pub over_us: Micros,
    /// In the policy's words.
    pub why: String,
    /// Its last seconds, oldest first; empty for a round of longer ago.
    pub end: Vec<Moment>,
    /// The part of the screen in which anything had moved.
    pub part: Option<Rect>,
}

/// One frame of a round's end. The times are before its end.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Moment {
    pub before_us: Micros,
    #[serde(skip)]
    pub jpeg: Bytes,
    /// What the policy held after its tick on this frame.
    pub state: String,
    /// What it did from this frame on, up to the next one here.
    pub gave: Vec<Gave>,
    /// How many of its ticks came to nothing in that time.
    pub lost: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Gave {
    pub line: String,
    pub before_us: Micros,
    /// When it reached the app; `None` when it had not by the end.
    pub landed_us: Option<Micros>,
    /// Why it never will: the gate's or the shell's reason.
    pub why_not: Option<String>,
}

/// A frame of the last seconds, and what the policy made of it.
struct Past {
    captured_us: Micros,
    jpeg: Bytes,
    state: String,
    /// The actions' ids and lines.
    acts: Vec<(String, String, Micros)>,
    lost: bool,
}

#[derive(Default)]
pub(crate) struct Rounds {
    past: VecDeque<Past>,
    moved: VecDeque<(Micros, Rect)>,
    pub(crate) over: VecDeque<Round>,
    /// How many ended, those kept no more too.
    pub(crate) ended: u64,
    began: Option<(u64, Micros)>,
    /// The policy was held in the one under way.
    held: bool,
    /// How long each revision has played in the one under way, and up to when that is counted.
    played: BTreeMap<u64, Micros>,
    counted_us: Option<Micros>,
    best: Option<f64>,
    last: Option<f64>,
    /// The first score in the one under way, and whether there was another after it.
    first: Option<(f64, bool)>,
    /// The first score there was at all: what a round that begins anew begins with.
    fresh: Option<f64>,
    /// What the round before ended with, when the policy itself said that it was over, for as long as
    /// the score has not fallen since: one that goes on from there never does.
    left: Option<f64>,
    /// When the score rose last in the one under way, or that began: `None` without a score.
    pub(crate) gained_us: Option<Micros>,
    /// The policy itself says when one is over: its score alone does not.
    pub(crate) says: bool,
    /// It said so on the tick before.
    just: bool,
}

impl Rounds {
    /// A frame came in.
    pub fn frame(&mut self, captured_us: Micros, changed: &Changed) {
        if let Changed::Rects { rects } = changed {
            let all = rects.iter().copied().reduce(around);
            self.moved.extend(all.map(|rect| (captured_us, rect)));
        }
        while (self.moved.front()).is_some_and(|(at, _)| at + MOVED_US < captured_us) {
            self.moved.pop_front();
        }
    }

    /// The policy ticked on the frame `captured_us` was taken at.
    pub fn ticked(
        &mut self,
        captured_us: Micros,
        jpeg: &Bytes,
        state: &Value,
        acts: Vec<(String, String, Micros)>,
    ) {
        match self.past.back_mut() {
            Some(last) if last.captured_us == captured_us => last.acts.extend(acts),
            _ => self.past.push_back(Past {
                captured_us,
                jpeg: jpeg.clone(),
                state: told(state),
                acts,
                lost: false,
            }),
        }
        self.lets_go(captured_us);
    }

    /// The tick on that frame came to nothing: the policy holds what it held.
    pub fn lost(&mut self, captured_us: Micros, jpeg: &Bytes, state: &Value) {
        if (self.past.back()).is_none_or(|past| past.captured_us < captured_us) {
            self.past.push_back(Past {
                captured_us,
                jpeg: jpeg.clone(),
                state: told(state),
                acts: Vec::new(),
                lost: true,
            });
        }
        self.lets_go(captured_us);
    }

    fn lets_go(&mut self, captured_us: Micros) {
        while (self.past.front()).is_some_and(|past| past.captured_us + END_US * 2 < captured_us) {
            self.past.pop_front();
        }
    }

    /// The policy does not tick for a while, and whoever plays does not play: that time is nobody's.
    pub fn hold(&mut self) {
        self.held |= self.began.is_some();
        self.counted_us = None;
    }

    /// What the tick said of the score, and `over`: that a round ended now. As long as the policy never
    /// said that word one is over where the score falls back. `revision` is the one that ticked, and the
    /// first with its source. Returns whether one is.
    pub fn score(
        &mut self,
        score: Option<f64>,
        over: Option<&str>,
        (revision, same): (u64, u64),
        now_us: Micros,
        sent: &[Sent],
    ) -> bool {
        let since = self.counted_us.replace(now_us).unwrap_or(now_us);
        *self.played.entry(same).or_default() += now_us.saturating_sub(since);
        let fell = (score.zip(self.last)).is_some_and(|(now, last)| now < last);
        // What the one under way has gained, and how much of that is gone now.
        let gained = (self.best.zip(self.first)).map_or(0.0, |(best, (first, _))| best - first);
        let lost = (self.best.zip(score)).map_or(0.0, |(best, score)| best - score);
        let why = match over {
            Some(why) => {
                if !std::mem::replace(&mut self.says, true) {
                    // What was taken for rounds before was guessed, by a policy that did not say it yet.
                    self.over.clear();
                    self.ended = 0;
                }
                (!std::mem::replace(&mut self.just, true)).then(|| why.to_string())
            }
            None => {
                self.just = false;
                // A point that was lost ends nothing: a game that begins anew has lost most of them.
                let back = fell && gained > 0.0 && lost * 2.0 > gained;
                (back && !self.says).then(|| "its score fell back".to_string())
            }
        };
        let after = over.is_none() && fell && (self.says || why.is_some() || gained <= 0.0);
        if score.is_some_and(|score| after || self.best.is_none_or(|best| score > best)) {
            self.gained_us = Some(now_us);
        }
        // What the last round came to stands there until the next one begins, which is now.
        let left = self.left.take_if(|_| after);
        let anew = matches!((left, self.first, score), (Some(left), Some((first, _)), Some(score))
            if first >= left && score < left);
        if !after {
            self.best = match (self.best, score) {
                (Some(best), Some(score)) => Some(best.max(score)),
                (best, score) => score.or(best),
            };
        }
        self.last = score.or(self.last);
        if let Some(score) = score {
            self.fresh.get_or_insert(score);
            self.first = Some(
                self.first
                    .map_or((score, false), |(first, _)| (first, true)),
            );
        }
        self.began.get_or_insert((revision, now_us));
        let ended = why.is_some();
        if let Some(why) = why {
            let (from, since_us) = self.began.take().expect("just put in");
            let played = std::mem::take(&mut self.played);
            let most = played.into_iter().max_by_key(|(_, us)| *us);
            self.ended += 1;
            self.over.push_back(Round {
                number: self.ended,
                from,
                to: revision,
                by: most.map_or(same, |(by, _)| by),
                score: self.best.take().map(|best| best - self.brought()),
                held: self.held,
                ran_us: now_us.saturating_sub(since_us),
                over_us: now_us,
                why,
                end: self.end(now_us, sent),
                part: self.moved.iter().map(|(_, rect)| *rect).reduce(around),
            });
            self.left = self.last.take().filter(|_| over.is_some());
            self.first = None;
            let ends = self.over.len().saturating_sub(ENDS_KEPT);
            for round in self.over.iter_mut().take(ends) {
                round.end.clear();
            }
            if self.over.len() > ROUNDS_KEPT {
                self.over.pop_front();
            }
        }
        if ended || anew {
            self.began = Some((revision, now_us));
            self.held = false;
        }
        if after || ended {
            self.first = score.filter(|_| after).map(|score| (score, false));
            self.best = if ended && over.is_some() { None } else { score };
        }
        ended
    }

    /// What the round under way began with, of a policy whose score goes on from where the last round
    /// left it. One that returns a score only at the end of each says nothing of where it began.
    fn brought(&self) -> f64 {
        match (self.first, self.left, self.fresh) {
            (Some((first, true)), Some(left), Some(fresh)) if first >= left && first > fresh => {
                left
            }
            _ => 0.0,
        }
    }

    /// The score of the round under way so far, as it will be when it is over.
    pub fn so_far(&self) -> Option<f64> {
        Some(self.best? - self.brought())
    }

    /// The last seconds, with all that was done in them.
    fn end(&self, now_us: Micros, sent: &[Sent]) -> Vec<Moment> {
        let from = now_us.saturating_sub(END_US);
        let past: Vec<&Past> = (self.past.iter())
            .filter(|past| past.captured_us >= from)
            .collect();
        let of = |id: &str| sent.iter().rev().find(|one| one.id == id);
        let landed = |id: &str| of(id).and_then(|one| one.inject_start_us);
        let shown = shown(&past, landed);
        let mut end: Vec<Moment> = Vec::new();
        for (at, past) in past.iter().enumerate() {
            if shown.contains(&at) {
                end.push(Moment {
                    before_us: now_us.saturating_sub(past.captured_us),
                    jpeg: past.jpeg.clone(),
                    state: past.state.clone(),
                    gave: Vec::new(),
                    lost: 0,
                });
            }
            let gave = past.acts.iter().map(|(id, line, at_us)| Gave {
                line: line.clone(),
                before_us: now_us.saturating_sub(*at_us),
                landed_us: landed(id).map(|at| now_us.saturating_sub(at)),
                why_not: of(id).filter(|one| one.never_posted()).and_then(Sent::why),
            });
            if let Some(moment) = end.last_mut() {
                moment.gave.extend(gave);
                moment.lost += u32::from(past.lost);
            }
        }
        end
    }
}

/// Which of these frames are shown: the first and the last, those that tell what came of the last
/// actions, the newest action first, and others at even distances for the rest.
fn shown(past: &[&Past], landed: impl Fn(&str) -> Option<Micros>) -> BTreeSet<usize> {
    let Some(last) = past.len().checked_sub(1) else {
        return BTreeSet::new();
    };
    let mut shown = BTreeSet::from([0, last]);
    let since = |at_us: Micros| past.iter().position(|past| past.captured_us >= at_us);
    // What it did on the last frame came after the end.
    let acts = (past[..last].iter().enumerate())
        .flat_map(|(at, past)| past.acts.iter().map(move |(id, ..)| (at, id)));
    let acts: Vec<_> = acts.collect();
    for (at, id) in acts.into_iter().rev().take(LAST_ACTIONS) {
        let after = landed(id)
            .into_iter()
            .flat_map(|at_us| AFTER_US.map(|us| at_us + us));
        for at in std::iter::once(at).chain(after.filter_map(since)) {
            if shown.len() < MOMENTS {
                shown.insert(at);
            }
        }
    }
    let gaps = MOMENTS - 1;
    let even = (0..gaps).map(|k| {
        past[0].captured_us
            + (past[last].captured_us - past[0].captured_us) * k as Micros / gaps as Micros
    });
    // From the last one back: the end is what it is about.
    for at in even.rev().filter_map(since) {
        if shown.len() < MOMENTS {
            shown.insert(at);
        }
    }
    shown
}

/// A state in words.
fn told(state: &Value) -> String {
    cut(&brief(state).to_string(), MOST_STATE)
}

/// A state with its long texts and lists cut short.
pub fn brief(value: &Value) -> Value {
    match value {
        Value::String(text) => cut(text, MOST_TEXT).into(),
        Value::Array(items) => {
            let mut first: Vec<Value> = items.iter().take(MOST_ITEMS).map(brief).collect();
            if items.len() > MOST_ITEMS {
                first.push(format!("… {} in all", items.len()).into());
            }
            first.into()
        }
        Value::Object(fields) => {
            let fields = fields
                .iter()
                .map(|(name, value)| (name.clone(), brief(value)));
            Value::Object(fields.collect())
        }
        other => other.clone(),
    }
}

fn cut(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.into(),
    }
}
