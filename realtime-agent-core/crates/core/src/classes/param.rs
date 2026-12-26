//! The values a team class takes: their kinds, defaults and limits, declared by its
//! author. The settings page is drawn from them.

use ra_model::used;
use ra_words::{Wording, say};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::BTreeMap;

use super::PartOf;

/// What a team class is for: ordinary tasks, or Live.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Normal,
    Live,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    pub name: String,
    pub kind: Kind,
    pub title: Wording,
    #[serde(default)]
    pub info: Wording,
    #[serde(default)]
    pub default: Option<Value>,
    /// The word for leaving it out. With it the parameter is optional: it starts left out, and so
    /// does what is made of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub none: Option<Wording>,
    /// Left out, it is the model of this other parameter, and what `none` says of it is that. It is
    /// needed where a file stands there: that one answers no question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_as: Option<String>,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    /// The name of a list beside it: it takes no more than there are in that one, votes of voters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_of: Option<String>,
    #[serde(default)]
    pub choices: Vec<String>,
    /// Of the kind `Part`: which.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of: Option<PartOf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Who does a part of the work: a model by its name, or another file by its name, whose whole
    /// team then does that part ([`super::There`]).
    Member,
    Model,
    LiveModel,
    /// Who does a part of the work, as `Member`, or a Live model that does it
    /// ([`crate::Config::with_live`]).
    AnyModel,
    /// A model that is asked about a picture of the screen.
    PictureModel,
    /// A model that answers short questions about such a picture: yes or no, or which of a few.
    /// Only here a decision model does ([`ra_model::Provider::decides`]).
    JudgeModel,
    Models,
    /// Models whose order counts, each once.
    OrderedModels,
    Members,
    Count,
    Seconds,
    Fraction,
    Number,
    Flag,
    Enum,
    /// One line of text.
    Text,
    /// A part of a team that thinks, by its name, with the values it has of its own
    /// ([`super::Part`]). Left out, it is as usual.
    Part,
}

impl Kind {
    /// Whether its value says who does a part of the work.
    pub fn does_a_part(self) -> bool {
        matches!(self, Self::Member | Self::AnyModel)
    }

    /// Whether its value is the name of one model.
    pub fn one_model(self) -> bool {
        matches!(
            self,
            Self::Member
                | Self::Model
                | Self::LiveModel
                | Self::AnyModel
                | Self::PictureModel
                | Self::JudgeModel
        )
    }
}

impl Kind {
    /// The places in a value of this kind that name a model, or a file in the place of one: each
    /// with the name of whoever stands there, which is the parameter's unless it has one.
    pub(super) fn slots<'a>(
        self,
        param: &str,
        value: &'a mut Value,
    ) -> Vec<(String, &'a mut Value)> {
        let own = |slot| (param.to_owned(), slot);
        match self {
            Self::Members => {
                let all = value.as_array_mut().into_iter().flatten();
                let slot = |one: &'a mut Value| {
                    let name = one["name"].as_str()?.to_owned();
                    Some((name, one.get_mut("model")?))
                };
                all.filter_map(slot).collect()
            }
            Self::Models | Self::OrderedModels => value
                .as_array_mut()
                .into_iter()
                .flatten()
                .map(own)
                .collect(),
            kind if kind.one_model() => vec![own(value)],
            _ => Vec::new(),
        }
    }

    /// The models that a value of this kind names, or the files in the place of some.
    pub fn named(self, value: &Value) -> Vec<&str> {
        let list = || value.as_array().into_iter().flatten();
        match self {
            Self::Members | Self::Models | Self::OrderedModels => {
                list().filter_map(model).collect()
            }
            kind if kind.one_model() => model(value).into_iter().collect(),
            _ => Vec::new(),
        }
    }
}

/// The model a value names: by itself, or in an object that says more ([`ra_model::used`]).
fn model(value: &Value) -> Option<&str> {
    value.get("model").unwrap_or(value).as_str()
}

/// The most entries of a list, and the most characters of a text whose file gives no `max`.
const MOST_ENTRIES: f64 = 32.0;
const MOST_CHARACTERS: f64 = 500.0;

impl Parameter {
    /// One that has to be filled in, until it is given a default or a word for leaving it out.
    pub fn new(
        name: &str,
        kind: Kind,
        title: impl Into<Wording>,
        info: impl Into<Wording>,
    ) -> Self {
        Self {
            name: name.into(),
            kind,
            title: title.into(),
            info: info.into(),
            default: None,
            none: None,
            same_as: None,
            min: None,
            max: None,
            max_of: None,
            choices: Vec::new(),
            of: None,
        }
    }

    /// One of the kind `Part`.
    pub fn part_of(
        of: PartOf,
        name: &str,
        title: impl Into<Wording>,
        info: impl Into<Wording>,
    ) -> Self {
        Self {
            of: Some(of),
            ..Self::new(name, Kind::Part, title, info)
        }
    }

    pub fn starts_as(self, value: impl Into<Value>) -> Self {
        Self {
            default: Some(value.into()),
            ..self
        }
    }

    pub fn between(self, min: f64, max: f64) -> Self {
        Self {
            min: Some(min),
            max: Some(max),
            ..self
        }
    }

    /// `none` is the word for leaving it out.
    pub fn or_none(self, none: impl Into<Wording>) -> Self {
        Self {
            none: Some(none.into()),
            ..self
        }
    }

    /// Left out, it is the model of the parameter `name`, which `none` says in words.
    pub fn or_as(self, name: &str, none: impl Into<Wording>) -> Self {
        Self {
            same_as: Some(name.into()),
            ..self.or_none(none)
        }
    }

    /// It with the most that `given` leaves it, where that is as many as a list has.
    pub fn within(&self, given: &BTreeMap<String, Value>) -> Cow<'_, Self> {
        let list = self.max_of.as_ref().and_then(|name| given.get(name));
        match list.and_then(Value::as_array).map(Vec::len) {
            None | Some(0) => Cow::Borrowed(self),
            Some(there) => Cow::Owned(Self {
                max: Some(self.max.unwrap_or(f64::MAX).min(there as f64)),
                ..self.clone()
            }),
        }
    }

    /// Whether what `given` has for it does not do.
    pub(crate) fn wrong(&self, given: &BTreeMap<String, Value>) -> bool {
        let value = given.get(&self.name).or(self.default.as_ref());
        match (value, self.kind) {
            (None, kind) => self.none.is_none() && kind != Kind::Part,
            (Some(value), Kind::Part) => !self.problems(value).is_empty(),
            (Some(value), _) => self.check(value).is_err(),
        }
    }

    /// Whether the declaration holds together.
    pub(crate) fn declared_well(&self) -> Result<(), String> {
        let name = &self.name;
        let wrong = if name.is_empty() {
            "a parameter needs a name".into()
        } else if self.min.zip(self.max).is_some_and(|(min, max)| min > max) {
            format!("{name}: min is above max")
        } else if self.kind == Kind::Enum && self.choices.is_empty() {
            format!("{name}: an enum needs choices")
        } else if self.kind == Kind::Part && self.of.is_none() {
            format!("{name}: it is to say which part it is")
        } else if self
            .none
            .as_ref()
            .is_some_and(|none| none.trim().is_empty())
        {
            format!("{name}: the word for leaving it out is missing")
        } else if self.none.is_some() && (self.default.is_some() || self.kind == Kind::Flag) {
            format!("{name}: one that may be left out has no default and is no flag")
        } else {
            return self.default.as_ref().map_or(Ok(()), |v| self.check(v));
        };
        Err(wrong)
    }

    /// The error names the parameter and says what it takes.
    pub fn check(&self, value: &Value) -> Result<(), String> {
        if self.kind == Kind::Part {
            return self.fits(value);
        }
        let in_bounds =
            |n: f64| self.min.is_none_or(|min| n >= min) && self.max.is_none_or(|max| n <= max);
        let name = |v: &Value| v.as_str().is_some_and(|s| !s.is_empty());
        // With how it is used, which is right when it can be said in its name.
        let used = |v: &Value| used::by_name(v.clone()).ok();
        let model = |v: &Value| used(v).is_some_and(|v| name(&v));
        let valid = match self.kind {
            Kind::Flag => value.is_boolean(),
            Kind::Count => value.as_u64().is_some_and(|n| in_bounds(n as f64)),
            Kind::Seconds => value
                .as_f64()
                .is_some_and(|n| n > 0.0 && n <= 86400.0 && in_bounds(n)),
            Kind::Fraction => value
                .as_f64()
                .is_some_and(|n| n > 0.0 && n <= 1.0 && in_bounds(n)),
            Kind::Number => value.as_f64().is_some_and(in_bounds),
            Kind::Enum => value
                .as_str()
                .is_some_and(|s| self.choices.iter().any(|v| v == s)),
            Kind::Text => value.as_str().is_some_and(|s| {
                let length = s.chars().count() as f64;
                !s.trim().is_empty()
                    && !s.contains(char::is_control)
                    && length <= self.max.unwrap_or(MOST_CHARACTERS)
                    && in_bounds(length)
            }),
            _ if self.kind.one_model() => model(value),
            _ => value.as_array().is_some_and(|items| {
                !items.is_empty()
                    && items.len() as f64 <= MOST_ENTRIES
                    && in_bounds(items.len() as f64)
                    && items.iter().enumerate().all(|(i, item)| match self.kind {
                        Kind::Models => model(item),
                        Kind::OrderedModels => model(item) && !items[..i].contains(item),
                        _ => used(item).is_some_and(|item| {
                            name(&item["name"])
                                && name(&item["model"])
                                && item.get("instruction").is_none_or(Value::is_string)
                                && item.as_object().is_some_and(|o| {
                                    o.keys().all(|key| {
                                        matches!(key.as_str(), "name" | "model" | "instruction")
                                    })
                                })
                        }),
                    })
            }),
        };
        if valid {
            Ok(())
        } else {
            Err(format!("parameter {} takes {}", self.name, self.takes()))
        }
    }

    /// The models that `value` names for it, or the files in the place of some: each with the name
    /// and the kind of the value that says so, which is one of a part's own where that names it.
    pub fn named<'a>(&self, value: &'a Value) -> Vec<(String, Kind, &'a str)> {
        if self.kind == Kind::Part {
            return self.named_in(value);
        }
        let named = self.kind.named(value).into_iter();
        named
            .map(|model| (self.name.clone(), self.kind, model))
            .collect()
    }

    /// Does `change` to each place of `value` that says which model: a name, or an object that has
    /// one.
    pub(super) fn change_models(&self, value: &mut Value, change: &mut dyn FnMut(&mut Value)) {
        match self.kind {
            Kind::Part => self.change_models_in(value, change),
            Kind::Models | Kind::OrderedModels | Kind::Members => {
                value.as_array_mut().into_iter().flatten().for_each(change);
            }
            kind if kind.one_model() => change(value),
            _ => {}
        }
    }

    /// What it takes, with its limits, in words.
    pub(crate) fn takes(&self) -> Wording {
        let (min, max) = (self.min, self.max);
        let words = |number: f64| Wording::from(number.to_string());
        // The kind's own limits hold too: above 0, and at most `top`.
        let within = |top: f64| {
            let max = words(max.map_or(top, |max| max.min(top)));
            match min.filter(|min| *min > 0.0) {
                Some(min) => say!("takes.from_to", min = words(min), max = max),
                None => say!("takes.above", max = max),
            }
        };
        let limits = match (min, max) {
            (Some(min), Some(max)) => say!("takes.from_to", min = words(min), max = words(max)),
            (Some(min), None) => say!("takes.at_least", min = words(min)),
            (None, Some(max)) => say!("takes.at_most", max = words(max)),
            (None, None) => Wording::default(),
        };
        let some = say!(
            "takes.some",
            min = words(min.unwrap_or(1.0).max(1.0)),
            max = words(max.unwrap_or(MOST_ENTRIES).min(MOST_ENTRIES))
        );
        match self.kind {
            Kind::LiveModel => say!("takes.live_model"),
            Kind::Member | Kind::Model | Kind::AnyModel | Kind::PictureModel | Kind::JudgeModel => {
                say!("takes.model")
            }
            Kind::Models => say!("takes.models", some = some),
            Kind::OrderedModels => say!("takes.ordered_models", some = some),
            Kind::Members => say!("takes.members", some = some),
            Kind::Count => say!("takes.count", limits = limits),
            Kind::Number => say!("takes.number", limits = limits),
            Kind::Seconds => say!("takes.seconds", limits = within(86400.0)),
            Kind::Fraction => say!("takes.number", limits = within(1.0)),
            Kind::Flag => say!("takes.flag"),
            Kind::Enum => say!("takes.one_of", all = self.choices.join(", ")),
            Kind::Part => say!("takes.one_of", all = self.parts().join(", ")),
            Kind::Text => {
                let max = words(max.unwrap_or(MOST_CHARACTERS));
                match min {
                    Some(min) => say!("takes.line_from", min = words(min), max = max),
                    None => say!("takes.line", max = max),
                }
            }
        }
    }
}
