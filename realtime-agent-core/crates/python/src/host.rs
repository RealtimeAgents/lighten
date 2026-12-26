//! The process of a session's file: made once, and made again when it ended.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

use ra_core::AgentConfig;
use ra_core::hand::{HandLimits, MemberParts, Parts};
use ra_core::round::RoundLimits;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::live::{OfLive, Written as WrittenLive};
use crate::look::{OfLook, Written as WrittenLook};
use crate::member::Written;
use crate::process::{Interpreter, Process, Source};
use crate::steps::{Hand, Round, Waits};
use crate::think::Thinks;

/// The one agent there is for a team that says the next step itself.
const MAIN: &str = "main";

pub(crate) struct Host {
    interpreter: Interpreter,
    source: Source,
    others: Vec<Source>,
    /// Which team is made, and with what.
    make: Value,
    /// What its models are told of the looks it brings: a line for each.
    looks: OnceLock<String>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    up: Option<Arc<Process>>,
    /// Why it ended, while nobody waited for anything: whoever needs it next is told.
    untold: Option<String>,
    /// It was started again by itself. After that only one who needs it does, and by then the
    /// user knows and has said that it goes on.
    again: bool,
}

/// What the file's code made of the values. Its objects have the same numbers each time.
#[derive(Deserialize)]
struct Made {
    /// Without one it has no `run`.
    team: Option<OfMember>,
    hand: Option<OfSteps>,
    hands: HashMap<String, OfSteps>,
    rounds: HashMap<String, OfSteps>,
    written: HashMap<String, OfMember>,
    /// It says the next step itself.
    thinks: Option<OfThinking>,
    /// It has a Live of its own.
    live: Option<OfLive>,
    looks: Vec<OfLook>,
}

#[derive(Deserialize)]
struct OfThinking {
    name: String,
    /// How many older screens it needs.
    keeps: usize,
}

#[derive(Deserialize)]
pub(crate) struct OfMember {
    pub object: u64,
    pub members: Vec<String>,
    /// It has a `told` of its own.
    pub told: bool,
}

#[derive(Deserialize)]
pub(crate) struct OfSteps {
    pub object: u64,
    pub name: String,
    /// Those it has rewritten.
    pub steps: Vec<String>,
    /// In seconds, by step.
    limits: HashMap<String, f64>,
    #[serde(default)]
    pub waits: Waits,
}

impl OfSteps {
    pub fn rewrites(&self, step: &str) -> bool {
        self.steps.iter().any(|one| one == step)
    }

    fn limit(&self, step: &str, base: Duration) -> Result<Duration, String> {
        match self.limits.get(step) {
            None => Ok(base),
            Some(seconds) => Duration::try_from_secs_f64(*seconds)
                .map_err(|_| format!("the limit of {step} in {} is no time", self.name)),
        }
    }
}

/// Which team it is, and with what.
pub(crate) fn team(id: &str, values: &Value, agents: &[AgentConfig]) -> Value {
    let models: HashMap<_, _> = agents.iter().map(|a| (&a.name, &a.model)).collect();
    json!({ "id": id, "values": values, "models": models })
}

impl Host {
    pub fn start(
        interpreter: &Interpreter,
        source: &Source,
        others: &[Source],
        id: &str,
        make: Value,
    ) -> Result<(Arc<Self>, Parts), String> {
        let host = Arc::new(Self {
            interpreter: interpreter.clone(),
            source: source.clone(),
            others: others.to_vec(),
            make,
            looks: OnceLock::new(),
            state: Mutex::default(),
        });
        let (process, made) = host.begins()?;
        *host.state.try_lock().expect("nobody has it yet") = State {
            up: Some(process),
            ..State::default()
        };
        let wrong = |error: String| format!("{}: {error}.", source.name());
        let made = serde_json::from_value(made).map_err(|error| wrong(error.to_string()))?;
        let parts = host.parts(id, made).map_err(wrong)?;
        Ok((host, parts))
    }

    /// This waits.
    fn begins(self: &Arc<Self>) -> Result<(Arc<Process>, Value), String> {
        let host = Arc::downgrade(self);
        let make = Some(("make", self.make.clone()));
        let ended = move |why, waited| {
            if let Some(host) = Weak::upgrade(&host) {
                host.ended(why, waited);
            }
        };
        let (own, others) = (&self.source, &self.others);
        Process::start(&self.interpreter, own, others, make, ended)
    }

    /// On the thread that minded the process.
    fn ended(self: &Arc<Self>, why: String, waited: bool) {
        let mut state = self.state.blocking_lock();
        if !waited {
            state.untold = Some(why);
        }
        // Otherwise one who needed it was faster.
        if state.up.as_ref().is_some_and(|up| up.is_over()) {
            state.up = None;
            if !std::mem::replace(&mut state.again, true) {
                match self.begins() {
                    Ok((process, _)) => state.up = Some(process),
                    Err(why) => state.untold = Some(why),
                }
            }
        }
    }

    /// The process, started when it is not there. An error is for the user, once.
    pub async fn up(self: &Arc<Self>) -> Result<Arc<Process>, String> {
        let mut state = self.state.lock().await;
        if let Some(why) = state.untold.take() {
            return Err(why);
        }
        if let Some(up) = &state.up
            && !up.is_over()
        {
            return Ok(up.clone());
        }
        let host = self.clone();
        let begins = tokio::task::spawn_blocking(move || host.begins());
        let (process, _) = begins.await.expect("it does not panic")?;
        Ok(state.up.insert(process).clone())
    }

    /// Which team it is, and with what ([`team`]).
    pub fn team(&self) -> &Value {
        &self.make
    }

    /// The lines of the looks it brings, after those of the commands.
    pub fn looks(&self) -> &str {
        self.looks.get().map_or("", String::as_str)
    }

    fn parts(self: &Arc<Self>, id: &str, made: Made) -> Result<Parts, String> {
        let hand = |of: OfSteps| -> Result<Arc<dyn ra_core::hand::Hand>, String> {
            let base = HandLimits::default();
            let limits = HandLimits {
                find: of.limit("find", base.find)?,
                act: of.limit("act", base.act)?,
                check: of.limit("check", base.check)?,
                verify: of.limit("verify", base.verify)?,
                permit: of.limit("permit", base.permit)?,
            };
            Ok(Arc::new(Hand::new(self.clone(), of, limits)))
        };
        let mut members: HashMap<String, MemberParts> = HashMap::new();
        for (name, of) in made.hands {
            members.entry(name).or_default().hand = Some(hand(of)?);
        }
        for (name, of) in made.rounds {
            let base = RoundLimits::default();
            let limits = RoundLimits {
                see: of.limit("see", base.see)?,
                decide: of.limit("decide", base.decide)?,
            };
            let round = Round::new(self.clone(), of, limits);
            members.entry(name).or_default().round = Some(Arc::new(round));
        }
        if let Some(OfThinking { name, keeps }) = made.thinks {
            let thinks = Thinks::new(self.clone(), name, keeps);
            members.entry(MAIN.into()).or_default().round = Some(Arc::new(thinks));
        }
        let mut parts = Parts {
            hand: made.hand.map(hand).transpose()?,
            members,
            ..Parts::default()
        };
        if let Some(of) = made.live {
            parts = parts.talks(WrittenLive::new(self.clone(), of));
        }
        if !made.looks.is_empty() {
            let lines = made.looks.iter().map(WrittenLook::line);
            let _ = self.looks.set(format!("\n{}", lines.collect::<String>()));
        }
        for of in made.looks {
            parts = parts.looks(WrittenLook::new(self.clone(), of)?);
        }
        for (name, of) in made.written {
            parts = parts.with(name, Written::new(self.clone(), of));
        }
        if let Some(of) = made.team {
            parts = parts.with(id, Written::new(self.clone(), of)).outermost(id);
        }
        Ok(parts)
    }

    pub async fn settled(self: &Arc<Self>) -> u64 {
        let up = self.state.lock().await.up.clone();
        let Some(up) = up else { return 0 };
        let mut call = up.call("ping", Value::Null);
        // An end is one way to settle.
        let _ = call.next().await;
        up.messages()
    }
}
