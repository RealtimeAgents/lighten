//! The parts of a team that thinks which another can stand in the place of: what a model is told of
//! what was before, what it is shown of the screen, who finds where something is, who says that it
//! is done. A value of the kind [`Kind::Part`] picks one by its name, `"recall"`, or with values of
//! its own beside that: `{"part": "last_pictures", "n": 5}`. Left out, it is as usual.
//!
//! The parts are code in Python (docs/extend/python.md), those of the app too. They are known here once a
//! file was run that brings them ([`register_parts`]), and this module knows only what they
//! declare.

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use ra_words::{Wording, say};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{Class, Kind, Mode, Parameter, Values};
use crate::page::Section;

/// Which part it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartOf {
    Memory,
    View,
    Finder,
    Judge,
}

/// The name of the one that is there when none is picked.
const USUAL: &str = "usual";

/// The word a value has the name under, beside the part's own.
const NAME: &str = "part";

/// A part, with what it declares, which is what a [`Class`] does: its name is the id, and its values
/// are checked and drawn as those of a team.
#[derive(Debug, Clone)]
pub struct Part {
    pub of: PartOf,
    pub declared: Class,
}

static PARTS: RwLock<Vec<Arc<Part>>> = RwLock::new(Vec::new());

impl Part {
    /// `id`: what a file calls it. That of one in a file of the user's ends in `@` and the file's
    /// name.
    pub fn new(
        of: PartOf,
        id: &str,
        title: impl Into<Wording>,
        info: impl Into<Wording>,
        params: Vec<Parameter>,
        page: Vec<Section>,
    ) -> Self {
        let declared = Class {
            id: id.into(),
            version: 1,
            modes: vec![Mode::Normal],
            title: title.into(),
            info: info.into(),
            params,
            page,
            lower: |_, _| {},
            code: None,
        };
        Self { of, declared }
    }

    /// Whether the declaration itself holds together.
    fn check(&self) -> Result<(), String> {
        let wrong = |what: String| Err(format!("part {}: {what}", self.declared.id));
        self.declared.holds_together().or_else(wrong)?;
        // Whoever works is the team's to say, and a part in a part could go on for ever.
        let works = |kind: Kind| kind.does_a_part() || matches!(kind, Kind::Members);
        let unfit =
            |p: &&Parameter| works(p.kind) || matches!(p.kind, Kind::LiveModel | Kind::Part);
        match self.declared.params.iter().find(unfit) {
            Some(param) => wrong(format!(
                "{}: a part can have models to ask, numbers, choices and texts of its own, and \
                 neither somebody who works nor another part",
                param.name
            )),
            None => Ok(()),
        }
    }
}

/// Puts these parts of the user's file `file` in the place of those it had; without a file, of those
/// the app comes with.
pub fn register_parts(file: Option<&str>, new: Vec<Part>) -> Result<(), String> {
    let of_file = |part: &Part| {
        part.declared
            .id
            .rsplit_once('@')
            .map(|(_, file)| file.to_owned())
    };
    let mut parts = PARTS.write().unwrap();
    parts.retain(|part| of_file(part).as_deref() != file);
    for (i, part) in new.iter().enumerate() {
        part.check()?;
        let same = |one: &Part| (one.of, &one.declared.id) == (part.of, &part.declared.id);
        if new[..i].iter().any(same) {
            return Err(format!("there are two parts {}", part.declared.id));
        }
    }
    parts.extend(new.into_iter().map(Arc::new));
    Ok(())
}

/// Every part that is known, those of the app first.
pub fn parts() -> Vec<Arc<Part>> {
    let mut parts = PARTS.read().unwrap().clone();
    parts.sort_by_key(|part| part.declared.id.contains('@'));
    parts
}

/// The name a value picks a part by, and the values beside it.
fn picked(value: &Value) -> Option<(&str, BTreeMap<String, Value>)> {
    if let Value::String(name) = value {
        return Some((name, BTreeMap::new()));
    }
    let own = value.as_object()?.iter().filter(|(key, _)| *key != NAME);
    let own = own.map(|(key, value)| (key.clone(), value.clone()));
    Some((value.get(NAME)?.as_str()?, own.collect()))
}

/// The value that picks the part `name` with these values.
fn value(name: &str, own: BTreeMap<String, Value>) -> Value {
    if own.is_empty() {
        return name.into();
    }
    let mut all = Map::from_iter(own);
    all.insert(NAME.into(), name.into());
    all.into()
}

/// What the parameters of the kind `Part` say of a value. For one of another kind none of this is
/// asked.
impl Parameter {
    /// The part a value picks, and the values it gives it.
    fn part(&self, value: &Value) -> Option<(Arc<Part>, BTreeMap<String, Value>)> {
        let (name, own) = picked(value)?;
        let all = PARTS.read().unwrap();
        let mut all = all.iter();
        let part = all.find(|part| Some(part.of) == self.of && part.declared.id == name)?;
        Some((part.clone(), own))
    }

    /// The names it takes.
    pub(super) fn parts(&self) -> Vec<String> {
        let parts = parts().into_iter().filter(|part| Some(part.of) == self.of);
        parts.map(|part| part.declared.id.clone()).collect()
    }

    /// The name of the part that a value of this kind picks.
    pub fn picks<'a>(&self, value: &'a Value) -> Option<&'a str> {
        match (self.kind, value) {
            (Kind::Part, Value::String(name)) => Some(name),
            (Kind::Part, value) => value.get(NAME)?.as_str(),
            _ => None,
        }
    }

    /// Those that can be picked in the place of the one there is when none is, of `parts`.
    pub fn others<'a>(&self, parts: &'a [Arc<Part>]) -> Vec<&'a Class> {
        let left_out = self.default.as_ref().and_then(picked);
        let left_out = left_out.map_or(USUAL, |(name, _)| name);
        let parts = parts.iter().filter(|part| Some(part.of) == self.of);
        let others = parts.map(|part| &part.declared);
        others.filter(|part| part.id != left_out).collect()
    }

    /// What is wrong with the values that are given, not yet with those that are not.
    pub(super) fn fits(&self, value: &Value) -> Result<(), String> {
        let name = &self.name;
        let Some((part, own)) = self.part(value) else {
            return Err(format!("parameter {name} takes {}", self.takes()));
        };
        for (key, value) in &own {
            let Some(param) = part.declared.param(key) else {
                let unknown = part.declared.unknown(&own).unwrap_or_default();
                return Err(format!("parameter {name}: {unknown}"));
            };
            let named = Self {
                name: format!("{name}.{key}"),
                ..param.clone()
            };
            named.check(value)?;
        }
        Ok(())
    }

    /// Everything that is wrong with a value, for whoever reads the file.
    pub(super) fn wrongs(&self, value: &Value) -> Vec<String> {
        let name = &self.name;
        let Some((part, own)) = self.part(value) else {
            return vec![format!("{name} takes {}, not {value}", self.takes())];
        };
        match part.declared.unknown(&own) {
            Some(unknown) => vec![format!("{name}: {unknown}")],
            None => {
                let wrongs = part.declared.wrongs(&own).into_iter();
                wrongs.map(|wrong| format!("{name}.{wrong}")).collect()
            }
        }
    }

    /// The same for Settings, by the name of the field it is said beside.
    pub(super) fn problems(&self, value: &Value) -> BTreeMap<String, Wording> {
        let name = &self.name;
        let Some((part, own)) = self.part(value) else {
            return [(name.clone(), say!("wrong.takes", what = self.takes()))].into();
        };
        if let Some(unknown) = part.declared.unknown(&own) {
            let unknown = format!("In {}: {unknown}.", part.declared.id);
            return [(name.clone(), unknown.into())].into();
        }
        let problems = part.declared.problems(&own).into_iter();
        problems
            .map(|(key, wrong)| (format!("{name}.{key}"), wrong))
            .collect()
    }

    /// The value with the part's defaults in it too: what a run was made with.
    pub(super) fn with_defaults(&self, value: &Value) -> Value {
        let Some((part, own)) = self.part(value) else {
            return value.clone();
        };
        let Values(own) = part.declared.meant(&own);
        self::value(&part.declared.id, own)
    }

    /// The value without what is the default anyway; nothing when that is all of it.
    pub(super) fn without_defaults(&self, value: &Value) -> Option<Value> {
        let Some((part, own)) = self.part(value) else {
            return Some(value.clone());
        };
        let own = part.declared.own(own);
        let value = self::value(&part.declared.id, own);
        (self.default.is_some() || value != USUAL).then_some(value)
    }

    /// [`Parameter::change_models`] for the values in `value`.
    pub(super) fn change_models_in(&self, value: &mut Value, change: &mut dyn FnMut(&mut Value)) {
        let Some((part, _)) = self.part(value) else {
            return;
        };
        for param in &part.declared.params {
            if let Some(own) = value.get_mut(&param.name) {
                param.change_models(own, change);
            }
        }
    }

    /// The models that the values in `value` name, with the names and the kinds of these.
    pub(super) fn named_in<'a>(&self, value: &'a Value) -> Vec<(String, Kind, &'a str)> {
        let Some((part, _)) = self.part(value) else {
            return Vec::new();
        };
        let own = part.declared.params.iter();
        let own = own.filter_map(|param| Some((param, value.get(&param.name)?)));
        let named = own.flat_map(|(param, value)| param.named(value));
        named
            .map(|(name, kind, model)| (format!("{}.{name}", self.name), kind, model))
            .collect()
    }
}

impl Class {
    /// The names of the parts that `values` pick, whether they are known here or not.
    pub fn parts(&self, values: &BTreeMap<String, Value>) -> Vec<String> {
        let params = self.params.iter();
        let picks = params.filter_map(|p| p.picks(values.get(&p.name).or(p.default.as_ref())?));
        picks.map(str::to_owned).collect()
    }
}
