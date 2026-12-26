//! A team that does a part in another. Where a value says who does a part of the work, it
//! is the name of a model or of another file, whose whole team then stands in that place.
//! To the others it is one member; its own are told from theirs by the place ([`Inside`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use serde_json::json;

use super::code::{Coded, only, works_in};
use super::files::{Chosen, File, Picked, Shipped, check_name, path};
use super::{Class, Kind, Lowered, Values, all};
use crate::AgentConfig;
use crate::checks::Checks;
use crate::member::{Inside, Team, join};

/// What the values of a file may name.
#[derive(Debug, Clone, Copy, Default)]
pub struct There<'a> {
    /// Where the user's files are.
    pub folder: Option<&'a Path>,
    /// The models. Where a file has the name of one too, the model is meant; and where it is not
    /// known which there are, every name is a model's.
    pub models: Option<&'a [String]>,
    /// The same with their providers' ids ([`super::Names::ids`]).
    pub ids: Option<&'a [(String, String)]>,
}

impl There<'_> {
    /// The file that is meant by `name`, when no model is.
    pub fn team(&self, name: &str) -> Result<Option<Picked>, String> {
        let is_file = || {
            check_name(name).is_ok()
                && (self
                    .folder
                    .is_some_and(|folder| path(folder, name).exists())
                    || Shipped::find(name).is_some()
                    || all().iter().any(|class| class.id == name))
        };
        if self.is_model(name) || !is_file() {
            return Ok(None);
        }
        Picked::find(self, name).map(Some)
    }

    fn is_model(&self, name: &str) -> bool {
        let named = |models: &[String]| models.iter().any(|model| model == name);
        self.models.is_none_or(named)
    }
}

impl Class {
    /// Adds to the session what it makes of its values, and what the files among these come to.
    /// Those are returned by their places, and before them the names of its own agents. `above`:
    /// the files it is a part of, the outermost first, and its own.
    pub(super) fn lowers(
        &self,
        values: &Values,
        there: &There,
        above: &mut Vec<String>,
        into: &mut Lowered,
    ) -> Result<(Vec<String>, BTreeMap<String, Chosen>), String> {
        let (first, code) = (into.agents.len(), into.code.len());
        let mut values = values.clone();
        super::blocks::by_name(&self.params, &mut values.0);
        let values = &values;
        (self.lower)(values, into);
        if let Some(code) = &self.code {
            code.lowers(&self.id, &self.title, &self.params, values, into);
        }
        let own = &into.agents[first..];
        let acts = own.iter().find(|agent| agent.may_act);
        let acts = acts.map(|agent| agent.name.clone());
        let own: Vec<_> = own.iter().map(|agent| agent.name.clone()).collect();
        let teams = match self.thinks() {
            true => self.thinks_with(there, above, &mut into.code[code])?,
            false => self.fills(values, there, above, first, into)?,
        };
        if let Some(own_code) = &self.code {
            into.code[code].members = own.clone();
            let agents = into.agents[first..].iter();
            let agents: Vec<_> = agents.filter(|a| own.contains(&a.name)).cloned().collect();
            if let Some(stated) = own_code.states(into.code[code].values(), &agents)? {
                into.takes = stated.takes;
                into.blocks = stated.blocks.clone();
                let by_own = if stated.hand { &own } else { &stated.hands };
                let there = into.agents[first..].iter().map(|agent| &agent.name);
                let there = there.filter(|agent| by_own.iter().any(|name| works_in(agent, name)));
                into.own_hand.extend(there.cloned());
            }
        }
        for team in teams.values() {
            into.takes = into.takes.and(team.takes);
        }
        // Alone, the first that may act does each task.
        let several = above.len() > 1 && own.len() > 1 || !teams.is_empty();
        if let Some(acts) = acts.filter(|_| several && self.code.is_none())
            && into.members.is_none()
        {
            into.members = Some(Team::new(&self.id, only(&acts)));
        }
        Ok((own, teams))
    }

    /// Whether it says the next step itself ([`super::Code::thinking`]).
    pub fn thinks(&self) -> bool {
        self.code.as_ref().is_some_and(super::Code::thinks)
    }

    /// Whether the way of the file `team` can stand in the place of a model among its values. An
    /// error is what may.
    pub fn may_have(&self, team: &Picked) -> Result<(), String> {
        let class = team.file.known()?;
        if self.thinks() && !class.thinks() {
            return Err(format!(
                "{} does not say its next steps itself, so nobody can ask it for them. A model can \
                 stand here, or a way that does",
                team.name
            ));
        }
        Ok(())
    }

    /// Puts the files among the values of one that thinks in there with all they hold: they think
    /// where it does, and are no agents.
    fn thinks_with(
        &self,
        there: &There,
        above: &mut Vec<String>,
        coded: &mut Coded,
    ) -> Result<BTreeMap<String, Chosen>, String> {
        let (mut teams, mut asks) = (BTreeMap::new(), std::mem::take(&mut coded.asks));
        for param in &self.params {
            let Some(value) = coded.values_mut().get_mut(&param.name) else {
                continue;
            };
            let alone = |named: &str| {
                Err(format!(
                    "{} takes a model alone, and {named} is a team",
                    param.name
                ))
            };
            if param.kind == Kind::Part {
                for (_, _, named) in param.named(value) {
                    if there.team(named)?.is_some() {
                        return alone(named);
                    }
                }
            }
            let does = param.kind.does_a_part() || param.kind == Kind::Members;
            for (place, slot) in param.kind.slots(&param.name, value) {
                let named = slot.as_str().unwrap_or_default().to_owned();
                let Some(team) = there.team(&named)? else {
                    continue;
                };
                if !does {
                    return alone(&named);
                }
                let fits = self.may_have(&team);
                fits.map_err(|why| format!("{}: {why}", param.name))?;
                let mut inner = Lowered::default();
                let (_, chosen) = team.lower(there, above, &mut inner)?;
                let of = inner.code.remove(0);
                *slot = json!({
                    "class": chosen.class, "version": chosen.version, "params": of.values(),
                });
                asks.retain(|asked| *asked != named);
                asks.extend(of.asks);
                teams.insert(place, chosen);
            }
        }
        coded.asks = asks;
        Ok(teams)
    }

    /// Puts the files among its values in the place of the agents that were made of them.
    fn fills(
        &self,
        values: &Values,
        there: &There,
        above: &mut Vec<String>,
        first: usize,
        into: &mut Lowered,
    ) -> Result<BTreeMap<String, Chosen>, String> {
        // Each agent is made of one value, in the order these are declared.
        let made = into.agents[first..].iter();
        let mut made: Vec<_> = made.map(|a| (a.name.clone(), a.model.clone())).collect();
        let mut teams = BTreeMap::new();
        for param in &self.params {
            let named = values.get(&param.name).map(|value| param.named(value));
            for (_, _, named) in named.into_iter().flatten() {
                let alone = |what: &str| {
                    Err(format!(
                        "{} takes {what}, and {named} is a team",
                        param.name
                    ))
                };
                let team = there.team(named)?;
                let does = param.kind.does_a_part() || param.kind == Kind::Members;
                let mine = made.iter().position(|(_, model)| does && model == named);
                let (Some(mine), team) = (mine, &team) else {
                    match team {
                        None => continue,
                        Some(_) => return alone("a model alone"),
                    }
                };
                let (name, _) = made.remove(mine);
                let Some(team) = team else {
                    if param.kind == Kind::AnyModel {
                        into.open.push(name);
                    }
                    continue;
                };
                let at = into.agents[first..].iter().position(|a| a.name == name);
                let at = first + at.expect("it was just there");
                if into.agents[at] != AgentConfig::new(&name, named, true) {
                    return alone(
                        "a model alone while something is set for that one: a backup, more \
                         instructions, its max output tokens, or that it only looks on",
                    );
                }
                let (inner, chosen) = team.inside(there, above, &name)?;
                into.agents.splice(at..=at, inner.agents);
                into.inner.extend(inner.inner);
                into.code.extend(inner.code);
                into.open.extend(inner.open);
                into.own_hand.extend(inner.own_hand);
                teams.insert(name, chosen);
            }
        }
        Ok(teams)
    }
}

impl Picked {
    /// What it comes to in the place `place` of another team.
    fn inside(
        &self,
        there: &There,
        above: &mut Vec<String>,
        place: &str,
    ) -> Result<(Lowered, Chosen), String> {
        let mut inner = Lowered::default();
        let (own, chosen) = self.lower(there, above, &mut inner)?;
        if inner.checks != Checks::default() {
            return Err(self.wrong(format!(
                "{} sets rules for the whole session, so it cannot do a part in another",
                chosen.declared.title
            )));
        }
        inner.stands_in(place, own);
        Ok((inner, chosen))
    }

    /// What it is made of, itself first, when it can do a part in those of the names `above`, each
    /// of which does one in the one before it.
    pub fn whole(&self, there: &There, above: &[&str]) -> Result<Chosen, String> {
        let mut above = above.iter().map(|name| (*name).into()).collect();
        let (_, chosen) = self.inside(there, &mut above, "")?;
        Ok(chosen)
    }
}

impl File {
    /// Whoever does a part of the work and is no model: the names of other files, or of nobody.
    pub fn others(&self, there: &There) -> Vec<String> {
        let Ok(class) = self.known() else {
            return Vec::new();
        };
        let does = |kind: Kind| kind.does_a_part() || kind == Kind::Members;
        let params = class.params.iter().filter(|p| does(p.kind));
        let named = params.filter_map(|p| Some(p.kind.named(self.params.get(&p.name)?)));
        let others = named.flatten().filter(|name| !there.is_model(name));
        others.map(str::to_owned).collect()
    }
}

impl Lowered {
    /// Whether all who act do so by a hand their team brings: then what the configuration
    /// has in `hand` to find and check things is for none of them.
    pub fn by_own_hand(&self) -> bool {
        let mut acts = self.agents.iter().filter(|agent| agent.may_act).peekable();
        acts.peek().is_some() && acts.all(|agent| self.own_hand.contains(&agent.name))
    }

    /// Takes the place `place` in another team. `own`: the names of its own agents, also
    /// of those that a team stands for.
    fn stands_in(&mut self, place: &str, own: Vec<String>) {
        if let ([one], None, []) = (&mut self.agents[..], &self.members, &self.code[..]) {
            // One model alone needs nobody to give it the work.
            one.name = place.into();
            self.open.iter_mut().for_each(|name| *name = place.into());
            return;
        }
        for name in (self.agents.iter_mut().map(|agent| &mut agent.name)).chain(&mut self.open) {
            *name = join(place, name);
        }
        let own_hand = self.own_hand.iter();
        self.own_hand = own_hand.map(|name| join(place, name)).collect();
        for code in &mut self.code {
            code.stands_in(place);
        }
        let inner = std::mem::take(&mut self.inner).into_iter();
        let inner = inner.map(|(name, member)| (join(place, &name), member.deeper(place)));
        self.inner = inner.collect();
        if let Some(way) = self.members.take() {
            let members: BTreeSet<_> = way.members.keys().cloned().chain(own).collect();
            let names = Arc::new(Inside::new(place, Some(way.outermost), members));
            for (name, member) in way.members {
                let member = member.inside(&names);
                self.inner.insert(names.outside(&name), member);
            }
        }
    }
}

impl Chosen {
    /// It, and all that do a part in it.
    pub fn all(&self) -> Vec<&Self> {
        let inside = self.teams.values().flat_map(Self::all);
        std::iter::once(self).chain(inside).collect()
    }
}
