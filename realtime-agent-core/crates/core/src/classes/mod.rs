//! The classes of teams. Each is: code that takes values, declared here with
//! their kinds, defaults and limits. A small file picks a class and fills in its values, and the
//! configuration names the one in use ([`files`]). A file holds
//! nothing else, so what cannot be said with a class's values is a new class, in code. The small
//! models that check and find things are no part of a way: they help in each ([`hand`]).
//!
//! The classes the app comes with are declared in `ours.rs`. Another, of this crate or of a
//! program that links it, is added with [`register`]; Settings then offers it like the others,
//! and draws its page from what it declares. So are those of a file of the user's, which may
//! change while the program runs ([`register_file`]).

pub mod blocks;
mod code;
pub mod files;
pub mod hand;
mod inner;
mod ours;
mod param;
mod part;
mod takes;
pub mod text;

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, LazyLock, RwLock};

use ra_model::used;
use ra_words::{Wording, say};
use serde::Serialize;
use serde_json::Value;

pub use blocks::Block;
pub use code::{Code, Coded, Stated};
pub use files::{Chosen, File, InUse, Picked};
pub use hand::HandConfig;
pub use inner::There;
pub use param::{Kind, Mode, Parameter};
pub use part::{Part, PartOf, parts, register_parts};
pub use takes::{Takes, WhyNot};

use crate::AgentConfig;
use crate::checks::Checks;
use crate::member::{AnyMember, Team};
use crate::page::{self, Section};

/// A class of teams, as its author declares it. Two of one id and version are the same.
#[derive(Debug, Clone, Serialize)]
pub struct Class {
    /// What a file calls it.
    pub id: String,
    /// A file is for one version. It goes up when a value changes its meaning or goes away; a new
    /// value with a default leaves the files of before as they are.
    pub version: u32,
    pub modes: Vec<Mode>,
    pub title: Wording,
    pub info: Wording,
    pub params: Vec<Parameter>,
    /// How Settings shows the parameters, each once.
    pub page: Vec<Section>,
    #[serde(skip)]
    pub lower: Lower,
    /// Code of its own that takes the tasks, for a class that has some.
    #[serde(skip)]
    pub code: Option<Code>,
}

/// Adds to the session what the class makes of its values. It gets values that passed the
/// declared checks, with the defaults filled in. The way for ordinary tasks is lowered first,
/// then the helpers, so Live's sees who is there. It makes the agents in the order in which their
/// values are declared: where two are the same model, that says which agent is whose.
pub type Lower = fn(&Values, &mut Lowered);

/// What the session runs: its agents, how they work together, and what they ask each other.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lowered {
    pub agents: Vec<AgentConfig>,
    /// The members written in code that give the agents their work ([`crate::member`]). Without
    /// them the first agent that may act does each task.
    pub members: Option<Team>,
    /// Those of the teams that do a part in another ([`There`]), by the session's names
    /// for them.
    pub inner: BTreeMap<String, AnyMember>,
    pub checks: Checks,
    /// The classes' own code, where they have some: each after that of the one it does a part in.
    pub code: Vec<Coded>,
    /// The switches it was made for. A class for ordinary tasks says so; one for Live finds here
    /// what those say, and takes away what does not go with it.
    pub takes: Takes,
    /// The agents whose model may be a Live one as well ([`Kind::AnyModel`]). Filled in by whoever
    /// lowers a class, from its values.
    pub open: Vec<String>,
    /// The agents that act by a hand their class's code brings ([`Stated::hand`]). Filled in from
    /// what that says.
    pub own_hand: BTreeSet<String>,
    /// Which of the app's blocks it has ([`Stated::blocks`]). None: all.
    pub blocks: Option<Vec<Block>>,
}

impl Lowered {
    pub fn has(&self, block: Block) -> bool {
        (self.blocks.as_ref()).is_none_or(|blocks| blocks.contains(&block))
    }
}

/// A file's values with the defaults filled in, by name. One that may be left out and was is not
/// there.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(transparent)]
pub struct Values(BTreeMap<String, Value>);

impl From<Values> for BTreeMap<String, Value> {
    fn from(values: Values) -> Self {
        values.0
    }
}

/// Each reads a parameter its class declares, so a value that is not there is one left out.
impl Values {
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.0.get(name)
    }

    /// A model or a text that may be left out.
    pub fn maybe(&self, name: &str) -> Option<String> {
        self.get(name).and_then(Value::as_str).map(str::to_owned)
    }

    /// A model that may be left out, by the one name that says how it is used too.
    pub fn model(&self, name: &str) -> Option<String> {
        let value = used::by_name(self.get(name)?.clone()).ok()?;
        value.as_str().map(str::to_owned)
    }

    pub fn text(&self, name: &str) -> String {
        self.maybe(name).unwrap_or_default()
    }

    pub fn number(&self, name: &str) -> f64 {
        self.get(name).and_then(Value::as_f64).unwrap_or_default()
    }

    pub fn count(&self, name: &str) -> u32 {
        self.number(name) as u32
    }

    pub fn flag(&self, name: &str) -> bool {
        self.get(name) == Some(&Value::Bool(true))
    }
}

impl Class {
    /// The values with the defaults filled in, or what is wrong with them: each with its name,
    /// what it takes and what it was given.
    pub fn values(&self, given: &BTreeMap<String, Value>) -> Result<Values, String> {
        if let Some(unknown) = self.unknown(given) {
            return Err(unknown);
        }
        let wrong = self.wrongs(given);
        if !wrong.is_empty() {
            return Err(wrong.join("; "));
        }
        let mut values = self.meant(given);
        for param in self.params.iter().filter(|p| p.kind == Kind::Part) {
            if let Some(value) = values.0.get_mut(&param.name) {
                *value = param.with_defaults(value);
            }
        }
        Ok(values)
    }

    /// What is said of a value it does not have.
    fn unknown(&self, given: &BTreeMap<String, Value>) -> Option<String> {
        let name = given.keys().find(|name| self.param(name).is_none())?;
        let names: Vec<_> = self.params.iter().map(|p| p.name.as_str()).collect();
        Some(match &names[..] {
            [] => format!("there is no value called {name}; there are none"),
            names => format!(
                "there is no value called {name}; there are {}",
                names.join(", ")
            ),
        })
    }

    /// What is wrong with the values it has, each with its name.
    fn wrongs(&self, given: &BTreeMap<String, Value>) -> Vec<String> {
        let params = self.params.iter().map(|p| p.within(given));
        let wrong = params.filter(|p| p.wrong(given));
        let says = |p: Cow<Parameter>| match given.get(&p.name) {
            Some(value) if p.kind == Kind::Part => p.wrongs(value),
            Some(value) => vec![format!("{} takes {}, not {value}", p.name, p.takes())],
            None => vec![format!("{} is missing: it takes {}", p.name, p.takes())],
        };
        wrong.flat_map(says).collect()
    }

    /// `given`, right or not, with the defaults and with whom one left out stands for.
    pub fn meant(&self, given: &BTreeMap<String, Value>) -> Values {
        let mut values = self.filled(given);
        for param in &self.params {
            let same = param.same_as.as_ref().and_then(|name| values.get(name));
            if let Some(same) = same.cloned() {
                values.0.entry(param.name.clone()).or_insert(same);
            }
        }
        values
    }

    /// `given`, right or not, with the defaults.
    pub fn filled(&self, given: &BTreeMap<String, Value>) -> Values {
        let mut values = given.clone();
        for param in &self.params {
            if let Some(default) = &param.default {
                values
                    .entry(param.name.clone())
                    .or_insert_with(|| default.clone());
            }
        }
        Values(values)
    }

    /// The parameters whose value is wrong, or missing where one is needed, each with what it
    /// takes: Settings says it beside the field. A value of a part's own is called by both names,
    /// `memory.n`.
    pub fn problems(&self, given: &BTreeMap<String, Value>) -> BTreeMap<String, Wording> {
        let params = self.params.iter().map(|p| p.within(given));
        let wrong = params.filter(|p| p.wrong(given));
        let says = |p: Cow<Parameter>| {
            let wrong = match given.get(&p.name) {
                Some(value) if p.kind == Kind::Part => return p.problems(value),
                None if p.kind.one_model() => say!("wrong.choose_model"),
                _ => say!("wrong.takes", what = self.wants(&p)),
            };
            [(p.name.clone(), wrong)].into()
        };
        wrong.flat_map(says).collect()
    }

    /// Those of `values` that are not the default anyway.
    fn own(&self, values: BTreeMap<String, Value>) -> BTreeMap<String, Value> {
        let own = values.into_iter().filter_map(|(name, value)| {
            let param = self.param(&name);
            let value = match param.filter(|p| p.kind == Kind::Part) {
                Some(param) => param.without_defaults(&value)?,
                None => value,
            };
            let default = param.and_then(|p| p.default.as_ref());
            // 20 is 20.0.
            let same = match (default.and_then(Value::as_f64), value.as_f64()) {
                (Some(default), Some(value)) => default == value,
                _ => default == Some(&value),
            };
            (!same).then_some((name, value))
        });
        own.collect()
    }

    /// What a parameter takes, in the unit its page shows it in.
    fn wants(&self, param: &Parameter) -> Wording {
        let mut items = self.page.iter().flat_map(|section| &section.items);
        let item = items.find(|item| item.param == param.name);
        match item.and_then(|item| item.unit.as_deref()) {
            Some(page::MINUTES) if param.kind == Kind::Seconds => {
                let most = param.max.unwrap_or(86_400.0) / 60.0;
                let limits = say!("takes.above", max = most.to_string());
                say!("takes.minutes", limits = limits)
            }
            _ => param.takes(),
        }
    }

    /// The parameter whose model does the work in `mode`: the first that says who does a part of
    /// it, or, for Live, which Live model. One that thinks may ask a model that is nobody's part:
    /// where no value says who does one, it is the first model it asks.
    pub fn main(&self, mode: Mode) -> Option<&Parameter> {
        let first = |fits: fn(Kind) -> bool| self.params.iter().find(|p| fits(p.kind));
        match mode {
            Mode::Normal => first(Kind::does_a_part).or_else(|| {
                let asked = |_: &_| self.thinks();
                first(|kind| kind == Kind::Model).filter(asked)
            }),
            Mode::Live => first(|kind| kind == Kind::LiveModel),
        }
    }

    /// What it makes of these values, right or not: which switches it takes with them, say. An error
    /// is of its own code, or of a file among them.
    pub fn lowered(
        &self,
        mode: Mode,
        given: &BTreeMap<String, Value>,
        there: &There,
    ) -> Result<Lowered, String> {
        let mut into = Lowered::default();
        if mode == Mode::Live {
            // Those behind it say the rest.
            into.takes = Takes::ALL;
        }
        self.lowers(&self.meant(given), there, &mut Vec::new(), &mut into)?;
        Ok(into)
    }

    pub fn param(&self, name: &str) -> Option<&Parameter> {
        self.params.iter().find(|p| p.name == name)
    }

    /// Whether the declaration itself holds together.
    fn check(&self) -> Result<(), String> {
        let wrong = |what: String| Err(format!("team class {}: {what}", self.id));
        self.holds_together().or_else(wrong)
    }

    fn holds_together(&self) -> Result<(), String> {
        let wrong = Err;
        if self.id.trim().is_empty() || self.title.trim().is_empty() || self.modes.is_empty() {
            return wrong("it needs an id, a title and what it is for".into());
        }
        for (i, param) in self.params.iter().enumerate() {
            if let Err(error) = param.declared_well() {
                return wrong(error);
            }
            if self.params[..i].iter().any(|p| p.name == param.name) {
                return wrong(format!("{} is declared twice", param.name));
            }
            if let Some(list) = param.max_of.as_ref().filter(|s| self.param(s).is_none()) {
                return wrong(format!(
                    "{} is at most as many as {list}, and there is none",
                    param.name
                ));
            }
            if let Some(same) = param.same_as.as_ref().filter(|s| self.param(s).is_none()) {
                return wrong(format!("{} is as {same}, and there is none", param.name));
            }
        }
        page::check(&self.page, &self.params)
    }
}

impl PartialEq for Class {
    fn eq(&self, other: &Self) -> bool {
        (&self.id, self.version) == (&other.id, other.version)
    }
}

static CLASSES: LazyLock<RwLock<Vec<Arc<Class>>>> = LazyLock::new(|| {
    let classes = ours::classes();
    for class in &classes {
        class.check().expect("a class of our own is declared well");
    }
    RwLock::new(classes.into_iter().map(Arc::new).collect())
});

/// Adds a class. Call it once, before Settings opens or the first session starts: a file can name
/// a class but bring no code.
pub fn register(class: Class) -> Result<(), String> {
    class.check()?;
    let mut classes = CLASSES.write().unwrap();
    if classes.iter().any(|c| c.id == class.id) {
        return Err(format!("there is a team class {} already", class.id));
    }
    classes.push(Arc::new(class));
    Ok(())
}

/// Puts these classes of the user's file `file` in the place of those it had. The id of each ends
/// in `@` and the file's name.
pub fn register_file(file: &str, new: Vec<Class>) -> Result<(), String> {
    let is_its = |class: &Class| class.id.rsplit_once('@').is_some_and(|(_, of)| of == file);
    let mut classes = CLASSES.write().unwrap();
    classes.retain(|class| !is_its(class));
    for (i, class) in new.iter().enumerate() {
        class.check()?;
        if new[..i].iter().any(|c| c.id == class.id) {
            return Err(format!("there are two team classes {}", class.id));
        }
    }
    classes.extend(new.into_iter().map(Arc::new));
    Ok(())
}

/// Every class, those of the app first.
pub fn all() -> Vec<Arc<Class>> {
    CLASSES.read().unwrap().clone()
}
