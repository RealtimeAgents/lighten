//! What the agents of a session ask each other, as a team makes it
//! ([`crate::classes`]).
//! No model or execution handle is part of this protocol.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

use crate::AgentConfig;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Checks {
    /// Whether Live hands jobs over; left out, it does where there is an agent to do them.
    pub live: Option<Delegate>,
    pub bindings: BTreeMap<String, Binding>,
    pub rules: Vec<Rule>,
    /// agent -> tool name -> binding
    pub tools: BTreeMap<String, BTreeMap<String, String>>,
    pub read_only: bool,
    pub trace: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Delegate {
    Normal,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub capability: Capability,
    pub targets: Vec<String>,
    #[serde(default = "timeout")]
    pub timeout_ms: u64,
}

impl Binding {
    /// The agents among those it asks.
    pub(crate) fn agents(&self) -> impl Iterator<Item = &str> {
        let agents = self.targets.iter();
        agents.filter_map(|target| target.strip_prefix("agent:"))
    }
}

fn timeout() -> u64 {
    10_000
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    Judge,
    Locate,
    Verify,
    Select,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    #[serde(default)]
    pub scope: Scope,
    pub on: Trigger,
    pub ask: String,
    pub require: Require,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    #[default]
    Normal,
    Live,
    Both,
}

impl Scope {
    pub fn includes(self, live: bool) -> bool {
        self == Self::Both || (self == Self::Live) == live
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    TargetKnown,
    ActionProposed,
    ActionResult,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Require {
    One,
    All,
    Advisory,
    AtLeast(usize),
}

impl Require {
    pub fn votes(self, targets: usize) -> usize {
        match self {
            Self::One => 1,
            Self::All => targets,
            Self::Advisory => 0,
            Self::AtLeast(n) => n,
        }
    }
}

impl Checks {
    pub fn models(&self) -> impl Iterator<Item = &str> {
        self.bindings
            .values()
            .flat_map(|b| &b.targets)
            .filter_map(|t| t.strip_prefix("model:"))
    }

    pub(crate) fn validate(&self, agents: &[AgentConfig]) -> Result<(), String> {
        if self.live.is_some() && !agents.iter().any(|a| a.live.is_some()) {
            return Err("checks.live needs a Live agent".into());
        }
        if self.rules.len() > 32 {
            return Err("checks.rules accepts at most 32 rules".into());
        }
        let mut names = HashSet::new();
        for a in agents {
            if a.name.is_empty() || !names.insert(&a.name) {
                return Err(format!("duplicate or empty agent name {}", a.name));
            }
        }
        for (name, binding) in &self.bindings {
            let field = format!("checks.bindings.{name}");
            if name.is_empty()
                || !(1..=32).contains(&binding.targets.len())
                || !(1..=120_000).contains(&binding.timeout_ms)
            {
                return Err(format!(
                    "{field} needs a name, 1..32 targets and timeout_ms in 1..120000"
                ));
            }
            let mut seen = HashSet::new();
            for t in &binding.targets {
                if !seen.insert(t) {
                    return Err(format!("{field} duplicate provider {t}"));
                }
                if t.strip_prefix("model:").is_some_and(|id| !id.is_empty()) {
                    continue;
                }
                if t.strip_prefix("agent:")
                    .is_some_and(|id| agents.iter().any(|a| a.name == id && a.live.is_none()))
                {
                    continue;
                }
                return Err(format!("{field} has no such turn-based provider {t}"));
            }
        }
        let binding = |key: &str| {
            self.bindings
                .get(key)
                .ok_or_else(|| format!("no such binding {key}"))
        };
        for (n, rule) in self.rules.iter().enumerate() {
            let b = binding(&rule.ask)?;
            let count = b.targets.len();
            if rule.require == Require::AtLeast(0) || rule.require.votes(count) > count {
                return Err(format!(
                    "checks.rules[{n}].require.at_least must be in 1..{count}"
                ));
            }
            let compatible = match rule.on {
                Trigger::TargetKnown => {
                    b.capability == Capability::Locate && rule.require == Require::One
                }
                Trigger::ActionProposed => b.capability == Capability::Judge,
                Trigger::ActionResult => {
                    matches!(b.capability, Capability::Judge | Capability::Verify)
                }
            };
            if !compatible {
                return Err(format!(
                    "checks.rules[{n}] incompatible capability or requirement for {:?}",
                    rule.on
                ));
            }
        }
        for (agent, tools) in &self.tools {
            if !names.contains(agent) {
                return Err(format!("checks.tools unknown agent {agent}"));
            }
            for (name, key) in tools {
                let b = binding(key)?;
                if !matches!(
                    (name.as_str(), b.capability),
                    ("find", Capability::Locate)
                        | ("check", Capability::Judge)
                        | ("verify", Capability::Verify)
                        | ("select", Capability::Select)
                ) {
                    return Err(format!("checks.tools.{agent}.{name} cannot use {}", key));
                }
            }
        }
        Ok(())
    }
}
