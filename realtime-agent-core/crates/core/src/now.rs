//! What a task is doing now, in one line: the same for everyone who shows it, the progress card, the
//! phone and the terminal.
//!
//! [`Line`] is told a task's steps, one after the other, and says after each what the line is. It has no
//! clock. A line that must stand for a while to be read says for how long, and what the line is after
//! that; of one that goes on it is said since when, where the time is worth reading: whoever shows it
//! puts that behind the words and lets it run.

use std::sync::LazyLock;

use ra_policy::Shows;
use ra_protocol::{ConfirmationState, ReceiptStatus};
use ra_words::{Wording, say};
use regex_lite::Regex;
use serde::{Deserialize, Serialize};

use crate::progress::{JobState, Phase, PolicyEvent, Progress, RequestKind, Step, WatchEvent};
use crate::{AtLimit, Which};

/// How long an action that ran stands there: the shell carries one out within a millisecond, and the
/// next request often goes out a third of a second later.
const READ_MS: f64 = 800.0;
/// How long it stands there that another version of a policy acts, or did better or worse.
const NEWS_MS: f64 = 4000.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Now {
    pub kind: Kind,
    pub words: Wording,
    /// Since when, on the clock of [`Progress::core_ms`], where the time it has taken is worth reading.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since_ms: Option<f64>,
    /// It stands for so long, from the step it came with on or from when it took the place of another,
    /// and then the line is `then`. The line of a later step takes its place at once.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holds_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub then: Option<Box<Now>>,
}

/// What sort of line it is, for the mark beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// The user has to say whether the task goes on.
    Paused,
    /// The user is asked something.
    Question,
    /// There is no way to its model, and it goes on by itself once there is.
    Trouble,
    /// The user has the mouse or the keyboard, and it waits until they leave them alone.
    Control,
    Action,
    /// It looks at what an action changed.
    Screen,
    /// A policy acts, or a model writes one.
    Policy,
    Thinking,
    /// It waits for something to show.
    Waiting,
    /// A command-line agent is at a job, and no model is asked meanwhile.
    Job,
}

/// The line of one task after the steps it was told so far. A [`Step::Start`] begins another.
#[derive(Debug, Default)]
pub struct Line {
    /// Why, and since when.
    paused: Option<(Wording, f64)>,
    /// What an agent asked in words, until the user says something to it.
    asked: Option<String>,
    /// The same as it was when the task was paused.
    asked_before: Option<String>,
    /// The questions before an action that are open, by the action.
    confirms: Vec<(String, Wording)>,
    /// The question whether a policy is written.
    policy_asked: Option<u64>,
    no_way_to: Option<String>,
    yields: bool,
    /// The actions that have not run, or whose screen is not at rest yet: the shell carries them out one
    /// after the other.
    actions: Vec<Doing>,
    /// The action that ran last, and until when it is to be read.
    ran: Option<(Wording, f64)>,
    policy_acts: bool,
    policy_stands: Option<Wording>,
    /// The last news of a version, and until when it is to be read.
    policy_news: Option<(Wording, f64)>,
    thinks: Thinks,
    /// What is waited for, by its number, and since when.
    watches: Vec<(u64, Wording, f64)>,
    /// The jobs that run, by their number, and since when.
    jobs: Vec<(u64, Wording, f64)>,
}

#[derive(Debug)]
struct Doing {
    id: String,
    words: Wording,
    ran: bool,
}

/// The requests that nothing has come of yet.
#[derive(Debug, Default)]
struct Thinks {
    since: Option<f64>,
    /// Since when a policy is written: what its writer mends before anything of it acts is the same
    /// writing.
    writes: Option<f64>,
    open: Vec<Request>,
}

#[derive(Debug)]
struct Request {
    reply_id: String,
    /// The model, when it writes a policy.
    writer: Option<String>,
    begun: bool,
}

impl Line {
    /// The line after this step; none when the task is over.
    pub fn take(&mut self, progress: &Progress) -> Option<Now> {
        let at = progress.core_ms;
        match &progress.step {
            Step::Start { .. } | Step::End { .. } => *self = Self::default(),
            Step::User { .. } => {
                self.asked = None;
                self.came_to_something();
            }
            Step::Request {
                reply_id,
                model,
                called,
                kind,
                ..
            } => {
                self.yields = false;
                // These two are asked beside whoever thinks about what to do.
                if !matches!(kind, RequestKind::Check | RequestKind::Watch) {
                    let writes = *kind == RequestKind::Write;
                    let thinks = &mut self.thinks;
                    thinks.since.get_or_insert(at);
                    if writes {
                        thinks.writes.get_or_insert(at);
                    }
                    thinks.open.push(Request {
                        reply_id: reply_id.clone(),
                        writer: writes.then(|| called.as_ref().unwrap_or(model).clone()),
                        begun: false,
                    });
                }
            }
            Step::FirstText { reply_id } => {
                self.no_way_to = None;
                let mut open = self.thinks.open.iter_mut();
                if let Some(request) = open.find(|request| request.reply_id == *reply_id) {
                    request.begun = true;
                }
            }
            Step::ReplyEnd { reply_id, .. } | Step::Cut { reply_id, .. } => {
                let open = &mut self.thinks.open;
                open.retain(|request| request.reply_id != *reply_id);
            }
            Step::Action {
                action_id,
                line,
                description,
                kind,
                ..
            } => {
                self.came_to_something();
                self.actions.push(Doing {
                    id: action_id.clone(),
                    words: does(kind, line, description.as_deref()),
                    ran: false,
                });
            }
            Step::Result {
                action_id, status, ..
            } => {
                let place = (self.actions.iter()).position(|action| action.id == *action_id);
                match place {
                    Some(place) if *status == ReceiptStatus::Applied => {
                        self.yields = false;
                        let action = &mut self.actions[place];
                        action.ran = true;
                        self.ran = Some((action.words.clone(), at + READ_MS));
                    }
                    Some(place) => drop(self.actions.remove(place)),
                    None => {}
                }
            }
            Step::Settled { action_id, .. } => {
                self.actions.retain(|action| action.id != *action_id);
            }
            Step::Confirm {
                action_id,
                state,
                text,
                ..
            } => {
                self.confirms.retain(|(id, _)| id != action_id);
                match state {
                    ConfirmationState::Shown => {
                        self.came_to_something();
                        self.confirms.push((action_id.clone(), text.clone()));
                    }
                    ConfirmationState::PreAuthorized => self.came_to_something(),
                    _ => {}
                }
            }
            Step::Say { .. } => {
                self.answers_the_pause();
                self.came_to_something();
            }
            // Of what they said for their memory the card shows this and no words.
            Step::Memory { .. } => self.answers_the_pause(),
            Step::Ask { text } => {
                self.asked = Some(text.clone());
                self.came_to_something();
            }
            Step::Remember { .. } | Step::Actor { .. } => self.came_to_something(),
            Step::Trouble { model, waits, .. } => {
                self.no_way_to = waits.then(|| model.clone());
            }
            Step::ControlRefused {} => self.yields = true,
            Step::Policy {
                event,
                version,
                was,
                means,
                ..
            } => {
                self.yields = false;
                self.thinks.writes = None;
                self.policy_acts = !matches!(event, PolicyEvent::Held | PolicyEvent::Ended);
                if *event == PolicyEvent::Began {
                    self.policy_stands = None;
                }
                if let Some(news) = news(*event, *version, *was, *means) {
                    self.policy_news = Some((news, at + NEWS_MS));
                }
            }
            Step::PolicyShows(shows) => self.policy_stands = Some(stands(shows)),
            Step::PolicyAsk { question, .. } => self.policy_asked = Some(*question),
            Step::PolicyAnswered { question, .. } => {
                self.policy_asked.take_if(|asked| asked == question);
            }
            Step::Job {
                job,
                agent,
                state,
                text,
            } => {
                let words = dotted(agent.into(), text.into());
                let runs = *state == JobState::Running;
                match self.jobs.iter().position(|(number, ..)| number == job) {
                    Some(place) if runs => self.jobs[place].1 = words,
                    Some(place) => drop(self.jobs.remove(place)),
                    None => {
                        self.came_to_something();
                        self.jobs.extend(runs.then_some((*job, words, at)));
                    }
                }
            }
            Step::Watch {
                event,
                number,
                text,
                ..
            } => match event {
                WatchEvent::Waiting => {
                    self.came_to_something();
                    let what = say!("doing.quoted", what = text);
                    self.watches.push((*number, what, at));
                }
                WatchEvent::Over => self.watches.retain(|(which, ..)| which != number),
                _ => {}
            },
            Step::Pause { text, limit, .. } => {
                let why = limit.as_ref().map_or(text.clone(), at_limit);
                self.paused = Some((why, at));
                self.asked_before = self.asked.clone();
                self.came_to_something();
            }
            Step::Resume {} => {
                self.yields = false;
                if let Some((_, paused)) = self.paused.take() {
                    for (.., since) in &mut self.watches {
                        *since += at - paused;
                    }
                }
            }
            Step::Effect { .. }
            | Step::PolicyKeep { .. }
            | Step::PolicyWaits { .. }
            | Step::MemoryOver { .. }
            | Step::Waits { .. } => {}
        }
        self.now(at, progress.phase)
    }

    /// What the user said to a paused task is answered, and so was no answer to what an agent had asked before.
    fn answers_the_pause(&mut self) {
        if self.paused.is_some() {
            self.asked = self.asked_before.clone();
        }
    }

    /// A reply has come to something, or the user has said something new: nobody thinks about that any
    /// more.
    fn came_to_something(&mut self) {
        self.thinks = Thinks::default();
        self.yields = false;
    }

    /// The line as things stand. What comes first, here and in [`Self::at_work`], wins.
    fn now(&self, at: f64, phase: Phase) -> Option<Now> {
        if let Some((why, _)) = &self.paused {
            return Some(Now::of(Kind::Paused, why.clone()));
        }
        // What the task stands still for comes before the question that it asks beside it.
        let confirm = self.confirms.last().filter(|_| phase != Phase::Asking);
        let asked = || self.asked.as_ref().map(Wording::from);
        let question = confirm.map(|(_, text)| text.clone()).or_else(asked);
        match question {
            Some(question) => Some(Now::of(Kind::Question, question)),
            None => (phase == Phase::Running).then(|| self.at_work(at)),
        }
    }

    /// The same while its agents are at work, at a time until which no step comes.
    fn at_work(&self, at: f64) -> Now {
        if self.policy_asked.is_some() {
            return Now::of(Kind::Question, say!("doing.asks_for_policy"));
        }
        if let Some(model) = &self.no_way_to {
            return Now::of(Kind::Trouble, say!("doing.no_way", model = model));
        }
        if self.yields {
            return Now::of(Kind::Control, say!("doing.yields"));
        }
        // What is still to be read, and what comes then.
        let held = |kind, news: &Option<(Wording, f64)>| {
            let (words, until) = news.as_ref().filter(|(_, until)| at < *until)?;
            Some(Now {
                holds_ms: Some(((until - at) * 1e3).round() / 1e3),
                then: Some(Box::new(self.at_work(*until))),
                ..Now::of(kind, words.clone())
            })
        };
        if let Some(ran) = held(Kind::Action, &self.ran) {
            return ran;
        }
        if let Some(action) = self.actions.first() {
            return match action.ran {
                true => Now::of(Kind::Screen, say!("doing.looks")),
                false => Now::of(Kind::Action, action.words.clone()),
            };
        }
        if self.policy_acts {
            return held(Kind::Policy, &self.policy_news).unwrap_or_else(|| {
                let stands = self.policy_stands.clone();
                Now::of(Kind::Policy, stands.unwrap_or_else(|| say!("policy.acts")))
            });
        }
        let thinks = &self.thinks;
        let writer = |request: &Request| Some((request.writer.clone()?, request.begun));
        if let Some((model, begun)) = thinks.open.iter().rev().find_map(writer) {
            let words = match begun {
                true => say!("policy.writes", model = model),
                false => say!("policy.thinks", model = model),
            };
            return Now::lasting(Kind::Policy, words, thinks.writes.or(thinks.since));
        }
        let thinking = Now::of(Kind::Thinking, say!("doing.thinking"));
        if !thinks.open.is_empty() {
            return thinking;
        }
        let waits = self.watches.iter().map(|(.., since)| *since);
        if let Some(since) = waits.reduce(f64::min) {
            let what = self.watches.iter().map(|(_, what, _)| what.clone());
            let what = Wording::one_of(&what.collect::<Vec<_>>());
            let words = say!("doing.waits_for", what = what);
            return Now::lasting(Kind::Waiting, words, Some(since));
        }
        if let Some((_, words, since)) = self.jobs.last() {
            return Now::lasting(Kind::Job, words.clone(), Some(*since));
        }
        // Between two replies.
        thinking
    }
}

impl Now {
    fn of(kind: Kind, words: Wording) -> Self {
        Self::lasting(kind, words, None)
    }

    fn lasting(kind: Kind, words: Wording, since_ms: Option<f64>) -> Self {
        Self {
            kind,
            words,
            since_ms,
            holds_ms: None,
            then: None,
        }
    }

    /// With its words as the user reads them.
    pub(crate) fn shown(self) -> Self {
        Self {
            words: self.words.shown().into(),
            then: self.then.map(|then| Box::new(then.shown())),
            ..self
        }
    }
}

// ---- words ----

/// What an action does, as it does it: "Clicking “Search”".
fn does(kind: &str, line: &str, description: Option<&str>) -> Wording {
    let (alone, on) = match kind {
        "mouse_down" => ("doing.press", "doing.press_on"),
        "mouse_up" | "key_up" | "release_all" => return say!("doing.release"),
        "move" => return say!("doing.move"),
        "drag" => ("doing.drag", "doing.drag_on"),
        "scroll" => ("doing.scroll", "doing.scroll_on"),
        "type" => ("doing.type", "doing.type_on"),
        "key" | "key_down" | "hold_key" => ("doing.key", "doing.key_on"),
        "wait" => return say!("doing.wait"),
        "open" => ("doing.open", "doing.open_on"),
        _ => ("doing.click", "doing.click_on"),
    };
    match acts_on(kind, line, description) {
        Some(what) => say!(on, what = what),
        None => say!(alone),
    }
}

/// What it acts on, in quotation marks: the words that the model wrote for it, else the control that its
/// line names, or what it opens; or the keys that it presses.
fn acts_on(kind: &str, line: &str, description: Option<&str>) -> Option<String> {
    // `click #17 "Save"`.
    static CONTROL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"^\w+ #\d+ "([^"]+)""#).expect("it is one"));
    let named = || Some(CONTROL.captures(line)?.get(1)?.as_str());
    let rest = line.split_once(' ').map(|(_, rest)| rest);
    let quoted = description.or_else(named);
    match (quoted.or(rest.filter(|_| kind == "open")), kind) {
        // The same marks in every language, as they always stood there.
        (Some(what), _) => Some(format!("“{what}”")),
        (None, "key" | "key_down") => rest.map(Into::into),
        _ => None,
    }
}

/// What is said for a while of a policy that acts.
fn news(
    event: PolicyEvent,
    version: u64,
    was: Option<u64>,
    means: Option<[f64; 2]>,
) -> Option<Wording> {
    Some(match (event, was, means) {
        (PolicyEvent::Changed, ..) => say!("policy.changed", version = version),
        (PolicyEvent::Better, _, Some([was, now])) => say!(
            "policy.better_by",
            version = version,
            was = Wording::number(was),
            now = Wording::number(now),
        ),
        (PolicyEvent::Better, ..) => say!("policy.better", version = version),
        (PolicyEvent::Back, Some(was), Some([its, now])) if its < now => {
            say!("policy.worse", was = was, version = version)
        }
        (PolicyEvent::Back, ..) => say!("policy.back", version = version),
        _ => return None,
    })
}

/// How a policy stands, with its version: in its own words, or without them by what is counted of it.
fn stands(shows: &Shows) -> Wording {
    let score = |key: &str, score: Option<f64>| {
        score.map(|score| say!(key, score = Wording::number(score)))
    };
    let round = shows.round.map(|n| say!("policy.round", number = n));
    // That of the round under way says little beside those that are over.
    let alone = shows.score.filter(|_| round.is_none());
    let best = shows.best.filter(|_| shows.best != shows.score);
    let counted = [
        round,
        score("policy.last", shows.last),
        score("policy.average", shows.mean),
        score("policy.score", alone),
        score("policy.best", best),
    ];
    let stands = match &shows.show {
        Some(show) => without_stop(show).into(),
        None => {
            (counted.into_iter().flatten().reduce(dotted)).unwrap_or_else(|| say!("policy.acts"))
        }
    };
    dotted(stands, say!("policy.version", version = shows.version))
}

/// A sentence among short facts has no full stop; three dots stay.
fn without_stop(text: &str) -> &str {
    let rest = text.strip_suffix(['.', '。']);
    rest.filter(|rest| !rest.ends_with('.')).unwrap_or(text)
}

fn dotted(first: Wording, next: Wording) -> Wording {
    say!("text.dotted", first = first, next = next)
}

/// Why a task is paused that has come to a limit: how much it has used.
fn at_limit(limit: &AtLimit) -> Wording {
    let used = match limit.which {
        Which::Rounds => say!("much.rounds", count = Wording::number(limit.used)),
        Which::Minutes => {
            let minutes = (limit.used * 10.0).round() / 10.0;
            say!("time.minutes", count = Wording::number(minutes))
        }
        Which::Usd => Wording::dollars(limit.used),
    };
    say!("doing.at_limit", used = used)
}
