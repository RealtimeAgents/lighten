//! A list of agents written by hand can say of each who takes over from it, who gets the hard
//! tasks and when it looks at the screen ([`AgentConfig`]). The members here
//! do that: such a list gets them.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use ra_model::Model;

use super::{Route, Switch, Watch};
use crate::config::{AgentConfig, CheckWhen, StuckConfig, Wake};
use crate::member::Team;

/// What cannot be, of what `agents` say of each other.
pub(crate) fn check(agents: &[AgentConfig]) -> Result<(), String> {
    for agent in agents {
        let name = &agent.name;
        let other = |to: &str| {
            let mut others = agents.iter().filter(|other| other.name != *name);
            others.any(|other| other.name == to && acts(other))
        };
        if let Some(rules) = &agent.when_stuck {
            if !other(&rules.to) {
                return Err(format!(
                    "agent `{name}`: when_stuck.to names `{}`, which is not another agent that may \
                     act",
                    rules.to
                ));
            }
            // A time a duration cannot hold would stop the session when it is first looked at.
            let time = |seconds| Duration::try_from_secs_f64(seconds).is_ok();
            let idle = rules.idle_s > 0.0 && time(rules.idle_s);
            if rules.refusals == 0 || rules.still_replies == 0 || rules.back_after == 0 || !idle {
                return Err(format!(
                    "agent `{name}`: when_stuck.refusals, still_replies and back_after must be at \
                     least 1, and idle_s above 0"
                ));
            }
            if !time(rules.judge_every_s) {
                return Err(format!(
                    "agent `{name}`: when_stuck.judge_every_s must be a number of seconds, 0 or \
                     more"
                ));
            }
        }
        if let Some(route) = &agent.route
            && !other(&route.hard_to)
        {
            return Err(format!(
                "agent `{name}`: route.hard_to names `{}`, which is not another agent that may act",
                route.hard_to
            ));
        }
    }
    Ok(())
}

/// Whether all who are to be asked are among `models`.
pub(crate) fn can_ask(
    agents: &[AgentConfig],
    models: &HashMap<String, Arc<dyn Model>>,
) -> Result<(), String> {
    for agent in agents {
        let judge = agent.when_stuck.as_ref().and_then(|it| it.judge.as_ref());
        if let Some(judge) = judge {
            let ability = judge.ability(models);
            ability.map_err(|why| format!("agent `{}`: when_stuck.judge: {why}", agent.name))?;
        }
        let check = agent.done_check.as_ref().and_then(|it| it.model.as_ref());
        if let Some(model) = check.filter(|model| !models.contains_key(*model)) {
            return Err(format!(
                "agent `{}` checks with the model `{model}`, which is not among the session's models",
                agent.name
            ));
        }
    }
    Ok(())
}

/// Whether `agent` says of others what only a team can do.
fn needs_others(agent: &AgentConfig) -> bool {
    agent.when_stuck.is_some() || agent.route.is_some() || checks(agent)
}

/// Whether a model is asked about the `done` of `agent`: the session asks it, whoever acts.
fn checks(agent: &AgentConfig) -> bool {
    let check = agent.done_check.as_ref();
    check.is_some_and(|check| check.when == CheckWhen::OnDone)
}

/// The team that does what `agents` say of each other, which is taken out of them: a session does
/// this with its own, unless its tasks go to a member that somebody names. `None` when no more is
/// said than when one looks at the screen: an agent does that by itself.
pub fn listed(agents: &mut [AgentConfig]) -> Option<Team> {
    if !agents.iter().any(needs_others) {
        return None;
    }
    let first = agents.iter().position(acts)?;
    let (main, model) = (agents[first].name.clone(), agents[first].model.clone());

    let mut members = BTreeMap::new();
    let taken: Vec<String> = agents.iter().map(|agent| agent.name.clone()).collect();
    // As a member no agent is called.
    let mut add = |name: String, member| {
        let names = std::iter::successors(Some(name), |name| Some(format!("{name}'")));
        let name = names.into_iter().find(|name| !taken.contains(name));
        let name = name.expect("there is always another");
        members.insert(name.clone(), member);
        name
    };
    // Who does the work of an agent that another can take over from.
    let mut does: BTreeMap<String, String> = BTreeMap::new();
    for agent in agents.iter_mut() {
        if let Some(rules) = agent.when_stuck.take() {
            let name = match agent.name == main {
                true => "switch".into(),
                false => format!("switch of {}", agent.name),
            };
            let name = add(name, switch(&agent.name, rules).into());
            does.insert(agent.name.clone(), name);
        }
    }
    let does = |agent: &str| does.get(agent).map_or(agent, String::as_str).to_string();

    let mut outermost = does(&main);
    // It is asked once, of the one that gets the task.
    let routes: Vec<_> = agents.iter_mut().map(|agent| agent.route.take()).collect();
    if let Some(route) = routes.into_iter().nth(first).flatten() {
        let route = Route {
            fast: outermost,
            strong: does(&route.hard_to),
            asks: model.clone(),
        };
        outermost = add("route".into(), route.into());
    }

    let mut watchers = Vec::new();
    for agent in agents.iter_mut().filter(|agent| !agent.may_act) {
        if agent.wake.is_empty() {
            continue;
        }
        let every = agent.wake.iter().find_map(|wake| match wake {
            Wake::Every(seconds) => Some(*seconds),
            _ => None,
        });
        agent.wake.retain(|wake| !matches!(wake, Wake::Every(_)));
        watchers.push((agent.name.clone(), every));
    }
    if !watchers.is_empty() || agents.iter().any(checks) {
        let watch = Watch {
            worker: outermost,
            watchers,
        };
        outermost = add("watch".into(), watch.into());
    }
    Some(Team { members, outermost })
}

fn acts(agent: &AgentConfig) -> bool {
    agent.may_act && agent.live.is_none()
}

fn switch(fast: &str, rules: StuckConfig) -> Switch {
    Switch {
        fast: fast.into(),
        strong: rules.to,
        refusals: rules.refusals,
        still_replies: rules.still_replies,
        idle_s: rules.idle_s,
        ask_again: rules.ask_again,
        fail: rules.fail,
        back_after: rules.back_after,
        judge: rules.judge,
        judge_every_s: rules.judge_every_s,
    }
}
