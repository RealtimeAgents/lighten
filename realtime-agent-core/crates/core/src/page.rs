//! The settings page of a team, as its class declares it (docs/use/teams.md, "The
//! settings page"): sections, the parameters in them, their words and controls. What draws it can
//! reach the user's keys, so a page is words and names from fixed lists: nothing in it runs, is
//! fetched or styles anything. It is checked here and nowhere else; the settings page draws what
//! passed.

use ra_words::Wording;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

use crate::classes::{Kind, Parameter};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub title: Wording,
    #[serde(default, skip_serializing_if = "str_is_empty")]
    pub info: Wording,
    /// Under Advanced, which the user opens, of the section that stands open under the same heading; under none,
    /// of the main model's. Without it the section stands open: that is for what most people choose.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub folded: bool,
    pub items: Vec<Item>,
}

fn str_is_empty(text: &Wording) -> bool {
    text.is_empty()
}

/// The unit that shows a parameter of kind `seconds` in minutes; the file has it in seconds.
pub const MINUTES: &str = "minutes";

/// One parameter on the page. What it leaves out is the parameter's own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub param: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<Wording>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub info: Option<Wording>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control: Option<Control>,
    /// The word after a number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// The words for an enum's choices, by choice.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub labels: BTreeMap<String, Wording>,
    /// Of a value that says how a model is used: what it says of the model in a few words, by the
    /// value as text.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub short: BTreeMap<String, Wording>,
    /// Shown only then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<When>,
}

impl Section {
    pub fn new(title: impl Into<Wording>, items: impl IntoIterator<Item = Item>) -> Self {
        Self {
            title: title.into(),
            info: Wording::default(),
            folded: false,
            items: items.into_iter().collect(),
        }
    }

    pub fn about(self, info: impl Into<Wording>) -> Self {
        Self {
            info: info.into(),
            ..self
        }
    }

    pub fn folded(self) -> Self {
        Self {
            folded: true,
            ..self
        }
    }
}

impl Item {
    pub fn new(param: &str) -> Self {
        Self {
            param: param.into(),
            title: None,
            info: None,
            control: None,
            unit: None,
            labels: BTreeMap::new(),
            short: BTreeMap::new(),
            when: None,
        }
    }

    pub fn unit(self, unit: &str) -> Self {
        Self {
            unit: Some(unit.into()),
            ..self
        }
    }

    /// Shown only while `param` is set.
    pub fn with(self, param: &str) -> Self {
        Self {
            when: Some(When {
                param: param.into(),
                is: None,
            }),
            ..self
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    Model,
    List,
    Switch,
    Slider,
    Number,
    Text,
    Choice,
}

/// That a parameter is set, or has the value `is`: an item is shown then (`when`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct When {
    pub param: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is: Option<Value>,
}

impl When {
    pub(crate) fn check(&self, params: &[Parameter]) -> Result<(), String> {
        let param = find(params, &self.param).map_err(|e| format!("param: {e}"))?;
        let Some(is) = &self.is else { return Ok(()) };
        if !matches!(param.kind, Kind::Flag | Kind::Enum) {
            return Err(format!(
                "is: fits a flag or enum parameter; {} is of kind {}",
                param.name,
                name(param.kind)
            ));
        }
        param.check(is).map_err(|e| format!("is: {e}"))
    }
}

/// How the file writes a kind or a control.
fn name(word: impl Serialize) -> String {
    serde_json::to_value(word)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn find<'a>(params: &'a [Parameter], name: &str) -> Result<&'a Parameter, String> {
    params.iter().find(|p| p.name == name).ok_or_else(|| {
        let names: Vec<_> = params.iter().map(|p| p.name.as_str()).collect();
        format!("there is no parameter {name}; it has {}", names.join(", "))
    })
}

/// The controls that fit a kind.
fn controls(kind: Kind) -> &'static [Control] {
    match kind {
        Kind::Member
        | Kind::Model
        | Kind::LiveModel
        | Kind::AnyModel
        | Kind::PictureModel
        | Kind::JudgeModel => &[Control::Model],
        Kind::Models | Kind::OrderedModels | Kind::Members => &[Control::List],
        Kind::Count | Kind::Seconds | Kind::Fraction | Kind::Number => {
            &[Control::Number, Control::Slider]
        }
        Kind::Flag => &[Control::Switch],
        Kind::Enum | Kind::Part => &[Control::Choice],
        Kind::Text => &[Control::Text],
    }
}

/// What is wrong with `page`: the place, and what is allowed there.
pub(crate) fn check(page: &[Section], params: &[Parameter]) -> Result<(), String> {
    let mut shown: Vec<&str> = Vec::new();
    for (s, section) in page.iter().enumerate() {
        if section.title.trim().is_empty() && !section.folded {
            return Err(format!("page[{s}].title: a section needs a heading"));
        }
        if section.items.is_empty() {
            return Err(format!(
                "page[{s}].items: a section shows at least one parameter"
            ));
        }
        for (i, item) in section.items.iter().enumerate() {
            item.check(params, &shown)
                .map_err(|e| format!("page[{s}].items[{i}].{e}"))?;
            shown.push(&item.param);
        }
    }
    // One left out could be set only by hand, and the user would not know of it.
    match params.iter().find(|p| !shown.contains(&p.name.as_str())) {
        Some(p) => Err(format!(
            "page: it shows every parameter; {} is missing",
            p.name
        )),
        None => Ok(()),
    }
}

impl Item {
    /// `shown`: the parameters before it on the page.
    fn check(&self, params: &[Parameter], shown: &[&str]) -> Result<(), String> {
        let param = find(params, &self.param).map_err(|e| format!("param: {e}"))?;
        if shown.contains(&self.param.as_str()) {
            return Err(format!(
                "param: {} is on the page already; each parameter is there once",
                self.param
            ));
        }
        let fitting = controls(param.kind);
        let control = self.control.unwrap_or(fitting[0]);
        if !fitting.contains(&control) {
            let names: Vec<_> = fitting.iter().map(name).collect();
            return Err(format!(
                "control: {} does not fit {}, which is of kind {} and takes {}",
                name(control),
                param.name,
                name(param.kind),
                names.join(" or ")
            ));
        }
        if control == Control::Slider
            && (param.min.is_none() || param.max.is_none() || param.none.is_some())
        {
            return Err(format!(
                "control: a slider needs a parameter with min and max, and without none; for {} take number",
                param.name
            ));
        }
        if self.unit.is_some() && !matches!(control, Control::Number | Control::Slider) {
            return Err("unit: it goes with the control number or slider".into());
        }
        if let Some(label) = self.labels.keys().find(|k| !param.choices.contains(k)) {
            return Err(format!(
                "labels.{label}: it goes with the control choice, for one of the parameter's choices ({})",
                param.choices.join(", ")
            ));
        }
        if let Some(when) = &self.when {
            when.check(params).map_err(|e| format!("when.{e}"))?;
            if !shown.contains(&when.param.as_str()) {
                return Err(format!(
                    "when.param: {} is not before it on the page",
                    when.param
                ));
            }
        }
        Ok(())
    }
}
