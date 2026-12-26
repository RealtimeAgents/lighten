//! A class whose tasks go to code of its own: a member ([`crate::member`]), with the hands and
//! rounds it brings. The models the user chose for it are at work as agents, whom the code gives
//! work by their names, or are asked by it.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;

use super::{Block, Kind, Lowered, Parameter, Takes, Values};
use crate::AgentConfig;
use crate::hand::{LiveParts, MemberParts, Parts};
use crate::member::ours::Watch;
use crate::member::{Inside, join};

type From<T> = dyn Fn(&Values, &[AgentConfig]) -> Result<T, String> + Send + Sync;

/// Makes what the session works with, once for each session that starts. It gets the class's
/// values, in which a value of the kind `Member` or `AnyModel` is the name of the agent that has
/// the model, and one of `Members` a list of such names; and the session's agents, with their
/// models.
#[derive(Clone)]
pub struct Code {
    makes: Arc<From<Parts>>,
    states: Option<Arc<From<Stated>>>,
    /// It thinks up its steps itself ([`Code::thinking`]).
    thinks: bool,
}

/// What a class's code says of itself with the values it has. What it does not say is not there.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Stated {
    /// The switches it takes.
    pub takes: Takes,
    /// All who work in it act by a hand it brings, so what the configuration has in `hand` to find
    /// and check things is not for them...
    pub hand: bool,
    /// ...or these of its members do.
    pub hands: Vec<String>,
    /// Which of the app's own blocks it has: its page shows them, and what the user set there holds
    /// for it. The others are not for it. Without it, it has all.
    #[serde(default)]
    pub blocks: Option<Vec<Block>>,
}

impl Code {
    pub fn new(
        makes: impl Fn(&Values, &[AgentConfig]) -> Result<Parts, String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            makes: Arc::new(makes),
            states: None,
            thinks: false,
        }
    }

    /// The same, for one that thinks up its steps itself ([`crate::round::Round::think`]). It comes to
    /// one agent, `main`, which has no model: what it makes gives that one its round. Its values are
    /// for it as the file has them, and whoever it names is a model it may ask.
    pub fn thinking(self) -> Self {
        Self {
            thinks: true,
            ..self
        }
    }

    pub(super) fn thinks(&self) -> bool {
        self.thinks
    }

    /// The same, for one that says more of itself, given what makes its parts: once each time its
    /// values are read. Without it the class's `lower` says which switches it takes
    /// ([`Lowered::takes`]), and it brings no hand.
    pub fn stating(
        self,
        states: impl Fn(&Values, &[AgentConfig]) -> Result<Stated, String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            states: Some(Arc::new(states)),
            ..self
        }
    }

    /// With the values of a file. Whoever does a part of the work becomes an agent: the first is
    /// called `main`, as the main model is in every team, and another by the name of
    /// its value; those of a list have names of their own.
    pub(super) fn lowers(
        &self,
        id: &str,
        title: &str,
        params: &[Parameter],
        values: &Values,
        into: &mut Lowered,
    ) {
        let agents = &mut into.agents;
        let (mut values, mut asks) = (values.clone(), Vec::new());
        let mut main = Some("main");
        if self.thinks {
            let named = params.iter().filter_map(|param| {
                let value = values.0.get(&param.name)?;
                let named = param.named(value).into_iter();
                Some(named.map(|(_, _, model)| model.to_owned()))
            });
            asks.extend(named.flatten());
            agents.push(AgentConfig::thinking("main", title));
            into.own_hand.insert("main".into());
        }
        for param in params.iter().filter(|_| !self.thinks) {
            let Some(value) = values.0.get_mut(&param.name) else {
                continue;
            };
            let words = |value: &Value| value.as_str().unwrap_or_default().to_owned();
            let list = || value.as_array().into_iter().flatten();
            match param.kind {
                Kind::Member | Kind::AnyModel => {
                    let name = main.take().unwrap_or(&param.name);
                    agents.push(AgentConfig::new(name, &words(value), true));
                    *value = name.into();
                }
                Kind::Members => {
                    agents.extend(list().map(|one| AgentConfig {
                        instruction: one["instruction"].as_str().map(str::to_owned),
                        ..AgentConfig::new(&words(&one["name"]), &words(&one["model"]), true)
                    }));
                    *value = list().map(|one| one["name"].clone()).collect();
                }
                Kind::Model | Kind::PictureModel | Kind::JudgeModel => {
                    asks.push(words(value));
                }
                Kind::Models | Kind::OrderedModels => asks.extend(list().map(words)),
                Kind::Part => {
                    let named = param.named(value).into_iter();
                    asks.extend(named.map(|(_, _, model)| model.to_owned()));
                }
                _ => {}
            }
        }
        let coded = Coded {
            code: self.clone(),
            id: id.into(),
            place: None,
            members: Vec::new(),
            values,
            asks,
        };
        into.code.push(coded);
    }

    /// What it says of itself, when it does. `agents`: its own.
    pub(super) fn states(
        &self,
        values: &Values,
        agents: &[AgentConfig],
    ) -> Result<Option<Stated>, String> {
        let states = self.states.as_ref();
        states.map(|states| states(values, agents)).transpose()
    }
}

impl PartialEq for Code {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.makes, &other.makes)
    }
}

impl fmt::Debug for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Code")
    }
}

/// The code of a class in use, with its file's values.
#[derive(Debug, Clone, PartialEq)]
pub struct Coded {
    code: Code,
    /// The class's.
    id: String,
    /// Where it stands, for one that does a part of the work in another.
    place: Option<String>,
    /// The names it has for its members, in the order of their values.
    pub(super) members: Vec<String>,
    values: Values,
    /// The models it asks by itself.
    pub asks: Vec<String>,
}

impl Coded {
    /// Its values, with the names of its members in them.
    pub(super) fn values(&self) -> &Values {
        &self.values
    }

    pub(super) fn values_mut(&mut self) -> &mut BTreeMap<String, Value> {
        &mut self.values.0
    }

    /// Its own among the session's `agents`, by the names it has for them.
    fn own(&self, agents: &[AgentConfig]) -> Vec<AgentConfig> {
        let own = |agent: &AgentConfig| {
            let mut agent = agent.clone();
            if let Some(place) = &self.place {
                let name = agent.name.strip_prefix(place)?.strip_prefix('.')?;
                agent.name = name.into();
            }
            Some(agent)
        };
        agents.iter().filter_map(own).collect()
    }

    /// In the place `place` of another, or its place there in one of a third.
    pub(super) fn stands_in(&mut self, place: &str) {
        self.place = Some(match &self.place {
            Some(deeper) => join(place, deeper),
            None => place.into(),
        });
    }

    /// Adds what its code makes for the session of `agents`. It comes after the one it stands in:
    /// a hand or a round holds for all who work below, until one of them has its own.
    pub(crate) fn adds(&self, agents: &[AgentConfig], parts: &mut Parts) -> Result<(), String> {
        let own = self.own(agents);
        let mut made = (self.code.makes)(&self.values, &own)?;
        let agent = |name: &String| own.iter().find(|agent| agent.name == *name);
        let is_team = |name: &String| agent(name).is_none();
        if made.outermost.is_none() && (self.place.is_some() || self.members.iter().any(is_team)) {
            // The first that may act does the work, as it does without a team.
            let acts = |name: &&String| agent(name).is_none_or(|agent| agent.may_act);
            if let Some(first) = self.members.iter().find(acts) {
                made = made.with(&self.id, only(first)).outermost(&self.id);
            }
        }
        let shared = |hand| MemberParts {
            hand: Some(hand),
            ..MemberParts::default()
        };
        let Some(place) = &self.place else {
            let (hand, members) = (made.hand.take(), std::mem::take(&mut made.members));
            *parts = made;
            // Not for the one the user talks with in Live, who is none of them.
            if let Some(hand) = hand.map(shared) {
                for name in &self.members {
                    give(name, &hand, agents, parts);
                }
            }
            for (name, own) in members {
                give(&name, &own, agents, parts);
            }
            return Ok(());
        };
        let members = self.members.iter().chain(made.written.keys()).cloned();
        let names = Inside::new(place, made.outermost, members.collect());
        let names = Arc::new(names);
        if let Some(hand) = made.hand {
            give(place, &shared(names.hand(hand)), agents, parts);
        }
        for (name, own) in made.members {
            let own = MemberParts {
                hand: own.hand.map(|hand| names.hand(hand)),
                round: own.round.map(|round| names.round(round)),
                live: LiveParts {
                    behind: own.live.behind.map(|name| names.outside(&name)),
                    ..own.live
                },
            };
            give(&names.outside(&name), &own, agents, parts);
        }
        for (name, member) in made.written {
            let member = member.inside(&names);
            parts.written.insert(names.outside(&name), member);
        }
        Ok(())
    }
}

/// Gives `own` to the member `name`: to all who work below it, when it is a team.
fn give(name: &str, own: &MemberParts, agents: &[AgentConfig], parts: &mut Parts) {
    let agents = agents.iter().filter(|agent| works_in(&agent.name, name));
    let mut all: Vec<_> = agents.map(|agent| &agent.name[..]).collect();
    if all.is_empty() {
        all.push(name);
    }
    for name in all {
        let member = parts.members.entry(name.into()).or_default();
        member.hand = own.hand.clone().or(member.hand.take());
        member.round = own.round.clone().or(member.round.take());
        if own.live != LiveParts::default() {
            member.live = own.live.clone();
        }
    }
}

/// Whether `agent` is the member `name`, or one of those that work in it.
pub(super) fn works_in(agent: &str, name: &str) -> bool {
    let rest = agent.strip_prefix(name);
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// A team whose member `worker` does all the work it gets.
pub(super) fn only(worker: &str) -> Watch {
    Watch {
        worker: worker.into(),
        watchers: Vec::new(),
    }
}
