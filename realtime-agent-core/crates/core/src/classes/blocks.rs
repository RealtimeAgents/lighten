//! What a team's file says beside the values of its class: the helpers, policies, Live, the limits
//! and which command-line agents it may hand work to. Each has the form it has in the
//! configuration's `session`, and stands in its place there field by field: what the file does not say
//! is the session's, and what that does not say is the app's default. So every team has what the user set for
//! all, until it says otherwise, and one file given to somebody holds all that is its own.

use std::collections::BTreeMap;

use ra_model::used;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::files::{File, Picked};
use super::{HandConfig, Mode, There};
use crate::{Config, PolicyConfig};

/// The blocks that a team may do without. The limits hold for every one, and whether it goes with
/// Live is one of the switches it takes ([`super::Takes`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Block {
    Hand,
    Policy,
    CliAgents,
}

/// The way for Live, as a file for Live alone says it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveBlock {
    pub class: String,
    pub version: u32,
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
}

/// Fields of one of the session's sections.
pub type Fields = Map<String, Value>;

/// Those of `policy` that are never a team's: what the user is asked before, for how long, where their
/// files are, and which program runs the code. A team comes from anybody.
const OF_THE_USER: [&str; 7] = [
    "ask_to_write",
    "ask_to_keep",
    "ask_s",
    "waits_days",
    "folder",
    "instructions",
    "helper",
];

/// `section`, with these fields in the place of its own. Below `deep` levels a field is taken whole.
fn over<T>(section: &T, own: &Fields, deep: usize) -> Result<T, String>
where
    T: Serialize + DeserializeOwned,
{
    fn put(into: &mut Value, own: &Fields, deep: usize) {
        let into = into.as_object_mut().expect("a section is an object");
        for (name, value) in own {
            match (into.get_mut(name), value) {
                (Some(there), Value::Object(own)) if deep > 0 => put(there, own, deep - 1),
                _ => _ = into.insert(name.clone(), value.clone()),
            }
        }
    }
    let mut whole = json!(section);
    put(&mut whole, own, deep);
    serde_path_to_error::deserialize(whole).map_err(|e| match e.path().to_string().as_str() {
        "." => e.inner().to_string(),
        place => format!("{place}: {}", e.inner()),
    })
}

impl File {
    /// The helpers this team has where the session has `session`.
    pub fn helpers(&self, session: Option<&HandConfig>) -> Result<HandConfig, String> {
        let session = session.cloned().unwrap_or_default();
        let hand = (self.hand.as_ref()).map(|own| over(&session, own, 0));
        hand.unwrap_or(Ok(session))
            .map_err(|e| format!("hand: {e}"))
    }

    /// Its policies. A session that says nothing of any has none.
    pub fn policies(&self, session: Option<&PolicyConfig>) -> Result<PolicyConfig, String> {
        let none = || serde_json::from_value(json!({"on": false})).expect("all have a default");
        let session = session.cloned().unwrap_or_else(none);
        let own = Self {
            policy: self.policy.clone(),
            ..Self::new("", 0, BTreeMap::new())
        };
        let policy = (own.without_the_user_s().policy).map(|own| over(&session, &own, 0));
        policy
            .unwrap_or(Ok(session))
            .map_err(|e| format!("policy: {e}"))
    }

    /// The same without what only the user says. Nothing of that in a team's file is heard.
    pub fn without_the_user_s(mut self) -> Self {
        if let Some(policy) = &mut self.policy {
            policy.retain(|name, _| !OF_THE_USER.contains(&name.as_str()));
        }
        self.policy = self.policy.filter(|policy| !policy.is_empty());
        self
    }

    /// `session` with what this team's file says in its place.
    pub fn put_over(&self, mut session: Config) -> Result<Config, String> {
        if self.hand.is_some() {
            session.hand = Some(self.helpers(session.hand.as_ref())?);
        }
        if self.policy.is_some() && !session.policy_settled {
            session.policy = Some(self.policies(session.policy.as_ref())?);
        }
        if let Some(own) = &self.limits {
            let limits = over(&session.limits, own, 1);
            session.limits = limits.map_err(|e| format!("limits: {e}"))?;
        }
        if let Some(own) = &self.cli_agents {
            (session.cli_agents.agents).retain(|agent| own.contains(&agent.name));
        }
        Ok(session)
    }

    /// The names of the models in it, those of others than its class's values as well, are `change`d.
    pub fn change_models(&mut self, change: &mut dyn FnMut(&mut Value)) {
        if let Ok(class) = self.known() {
            change_values(&class.params, &mut self.params, change);
        }
        if let Some(live) = &mut self.live
            && let Ok(class) = File::from(live.clone()).known()
        {
            change_values(&class.params, &mut live.params, change);
        }
        for block in [&mut self.hand, &mut self.policy].into_iter().flatten() {
            for (name, value) in block.iter_mut() {
                if NAMES.contains(&name.as_str()) {
                    in_block(value, change);
                }
            }
        }
    }

    /// With the models of this computer in the place of those it was written with: it says by which
    /// ids their providers know them. One that is not here keeps its name, unless another model has it.
    pub fn at_home(mut self, there: &There) -> Self {
        let named = std::mem::take(&mut self.models);
        let Some(ids) = there.ids.filter(|_| !named.is_empty()) else {
            return Self {
                models: named,
                ..self
            };
        };
        let mut away = BTreeMap::new();
        let mut names = BTreeMap::new();
        for (name, id) in named {
            let whole = |other: &str| other.eq_ignore_ascii_case(&id);
            let find = |same: &dyn Fn(&str) -> bool| {
                let here = ids.iter().filter(|(_, other)| same(other));
                let its = here.clone().find(|(own, _)| *own == name);
                its.or_else(|| here.clone().next())
            };
            match find(&whole).or_else(|| find(&|other| same_model(other, &id))) {
                Some((own, _)) => _ = names.insert(name, own.clone()),
                None => {
                    // By its id: under its name there may be another model here.
                    names.insert(name, id.clone());
                    away.insert(id.clone(), id);
                }
            }
        }
        self.change_models(&mut |value| {
            let name = match value {
                Value::Object(one) => one.get_mut("model"),
                value => Some(value),
            };
            if let Some(name) = name
                && let Some(own) = name.as_str().and_then(|name| names.get(name))
            {
                *name = own.as_str().into();
            }
        });
        self.models = away;
        self
    }
}

/// Whether two ids are of one model, reached in two places: `openai/gpt-6.2-sol` is `gpt-6.2-sol`, but of
/// two that both say whose they are only the same is.
fn same_model(one: &str, other: &str) -> bool {
    let parts = |id: &str| match id.rsplit_once('/') {
        Some((of, model)) => (Some(of.to_lowercase()), model.to_lowercase()),
        None => (None, id.to_lowercase()),
    };
    let ((of, model), (others, its)) = (parts(one), parts(other));
    model == its && (of.is_none() || others.is_none() || of == others)
}

/// The fields of `hand` and `policy` that name models, and in these the ones that do.
const NAMES: [&str; 6] = ["find", "check", "verify", "judge", "model", "after_round"];

fn in_block(value: &mut Value, change: &mut dyn FnMut(&mut Value)) {
    match value {
        Value::Array(all) => {
            // In `find` a word by itself is one of the ways to find something.
            let all = all.iter_mut().filter(|one| one.is_object());
            all.for_each(|one| in_block(one, change));
        }
        // What one that points is asked, `ask`, is a text and names nobody.
        Value::Object(one) if one.contains_key("model") => change(value),
        Value::Object(one) => {
            let inner = ["ask", "choose"]
                .into_iter()
                .find(|name| one.contains_key(*name));
            match inner.and_then(|name| one.get_mut(name)) {
                Some(Value::Array(asked)) => asked.iter_mut().for_each(change),
                Some(asked) => in_block(asked, change),
                None => change(value),
            }
        }
        name => change(name),
    }
}

/// [`super::Parameter::change_models`] for each of `values`.
pub(super) fn change_values(
    params: &[super::Parameter],
    values: &mut BTreeMap<String, Value>,
    change: &mut dyn FnMut(&mut Value),
) {
    for param in params {
        if let Some(value) = values.get_mut(&param.name) {
            param.change_models(value, change);
        }
    }
}

/// Each model that is used in a way of its own by the one name that says so ([`ra_model::used`]).
pub(super) fn by_name(params: &[super::Parameter], values: &mut BTreeMap<String, Value>) {
    change_values(params, values, &mut |value| {
        if let Ok(name) = used::by_name(value.clone()) {
            *value = name;
        }
    });
}

impl From<LiveBlock> for File {
    fn from(live: LiveBlock) -> Self {
        Self::new(&live.class, live.version, live.params)
    }
}

impl From<File> for LiveBlock {
    fn from(file: File) -> Self {
        Self {
            class: file.class,
            version: file.version,
            params: file.params,
        }
    }
}

impl Picked {
    /// The way for Live of this team, where the session has `session`: the values of that one hold
    /// where the team's say nothing, as long as both are of one class.
    pub fn live(&self, session: Option<Picked>) -> Option<Picked> {
        let Some(own) = &self.file.live else {
            return session.filter(Picked::talks);
        };
        let mut file = File::from(own.clone());
        let there = session.filter(|there| there.file.class == file.class);
        for (name, value) in there.into_iter().flat_map(|there| there.file.params) {
            file.params.entry(name).or_insert(value);
        }
        let live = Picked {
            mode: Mode::Live,
            name: self.name.clone(),
            file,
            path: self.path.clone(),
        };
        Some(live).filter(Picked::talks)
    }

    /// Whether a model is chosen that talks. Without one there is no Live yet, and nothing wrong.
    fn talks(&self) -> bool {
        let class = self.file.known().ok();
        let talks = class.as_ref().and_then(|class| class.main(Mode::Live));
        talks.is_none_or(|talks| self.file.params.contains_key(&talks.name))
    }
}
