//! What is known of how models of a family are used: data, in `models.json`, which says what each
//! field is.

use std::sync::LazyLock;

use ra_words::Wording;
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::client::merge;
use crate::config::{Effort, LineForm, ModelConfig, Observation, PointsConfig};
use crate::prices::Row;

static SHIPPED: LazyLock<Shipped> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../models.json")).expect("the shipped file reads")
});

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shipped {
    #[serde(rename = "about")]
    _about: IgnoredAny,
    families: Vec<Family>,
    models: Vec<Said>,
    costs: Costs,
    unfit: Vec<String>,
}

/// Whether the model of this provider's id cannot do a task step by step, whatever it sees.
pub fn is_unfit(model: &str) -> bool {
    let id = last_part(model);
    SHIPPED.unfit.iter().any(|word| id.contains(word.as_str()))
}

/// Up to which price of a million tokens written a model costs little, and up to which it is in the
/// middle.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Costs {
    low: f64,
    medium: f64,
}

/// How dear a model is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Cost {
    Low,
    Medium,
    High,
    /// As long as its session is open, also while nothing happens.
    Running,
}

impl Cost {
    /// Of a price a million tokens written.
    pub fn of(output: f64) -> Self {
        match &SHIPPED.costs {
            costs if output <= costs.low => Self::Low,
            costs if output <= costs.medium => Self::Medium,
            _ => Self::High,
        }
    }
}

/// What the app says of a model by itself.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Said {
    ids: Vec<String>,
    #[serde(default)]
    title: Option<String>,
    /// It is talked with in a session that stays open.
    #[serde(default)]
    pub live: bool,
    #[serde(default)]
    pub speed: Option<Speed>,
    /// It is on from the start, and listed first.
    #[serde(default)]
    pub recommended: bool,
    /// What it is recommended for, in a few words.
    #[serde(default)]
    pub best_for: Option<Wording>,
    /// It is on from the start ([`Said::starts_on`]).
    #[serde(default)]
    on: bool,
    /// Of one that is talked with: what that costs.
    #[serde(default)]
    talk_costs: Option<Published>,
    #[serde(default)]
    pub note: Option<Wording>,
}

/// What a maker publishes, in words for the user, with where it stands and when it was read.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Published {
    pub(crate) says: Wording,
    #[serde(rename = "source")]
    _source: IgnoredAny,
    #[serde(rename = "read")]
    _read: IgnoredAny,
}

/// How quick a model's steps are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Speed {
    Fast,
    Medium,
    Slow,
}

/// The part of a provider's id by which a model is known wherever it is reached.
pub(crate) fn last_part(model: &str) -> String {
    let id = model.to_lowercase();
    id.rsplit('/').next().unwrap_or_default().into()
}

impl Said {
    /// That of a model, by its provider's id.
    pub fn of(model: &str) -> Option<&'static Self> {
        let id = last_part(model);
        SHIPPED.models.iter().find(|said| said.ids.contains(&id))
    }

    /// What talking with it costs, in its maker's prices.
    pub fn talk_costs(&self) -> Option<&Wording> {
        self.talk_costs.as_ref().map(|costs| &costs.says)
    }

    /// The place a model one talks with has in the list: whom the app asks first.
    pub fn place(model: &str) -> Option<usize> {
        let id = last_part(model);
        let mut voices = SHIPPED.models.iter().filter(|said| said.live);
        voices.position(|said| said.ids.contains(&id))
    }

    /// Whether it stands in the menus as long as the user has not switched it off.
    pub fn starts_on(&self) -> bool {
        self.recommended || self.on
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Family {
    #[serde(rename = "family")]
    _family: IgnoredAny,
    /// What its ids begin with, in lower case.
    r#match: Vec<String>,
    #[serde(rename = "sources")]
    _sources: IgnoredAny,
    #[serde(default)]
    observation: Option<Observation>,
    #[serde(default)]
    points: Option<PointsConfig>,
    #[serde(default)]
    effort: Option<Effort>,
    #[serde(default)]
    extra: Option<serde_json::Value>,
    #[serde(default)]
    ask: Option<String>,
    #[serde(default)]
    answer: Option<String>,
    #[serde(default)]
    ask_extra: Option<serde_json::Value>,
    #[serde(default)]
    instruction: Option<String>,
    #[serde(default)]
    lines: Option<Vec<LineForm>>,
    #[serde(default)]
    cache_breakpoints: bool,
}

/// The first family that fits a model, told by the provider's id of it.
fn family(model: &str) -> Option<&'static Family> {
    let id = last_part(model);
    (SHIPPED.families.iter())
        .find(|family| family.r#match.iter().any(|begins| id.starts_with(begins)))
}

/// Whether a model's prompt cache takes OpenAI's `prompt_cache_breakpoint`, by the provider's id of
/// the model.
pub(crate) fn caches_at_breakpoints(model: &str) -> bool {
    family(model).is_some_and(|family| family.cache_breakpoints)
}

impl Observation {
    /// What a model is shown of the screen when its configuration does not say, by the
    /// provider's id of the model.
    pub fn usual(model: &str) -> Self {
        Self::of_family(model).unwrap_or_default()
    }

    /// What its family is known to be shown, by the provider's id of the model.
    pub(crate) fn of_family(model: &str) -> Option<Self> {
        family(model)?.observation
    }
}

/// What the user reads for the model of this provider's id: its maker's name for it, or the id.
pub fn called(model: &str) -> &str {
    let said = || Said::of(model)?.title.as_deref();
    let listed = || Some(Row::anywhere(model)?.name.as_str());
    said().or_else(listed).unwrap_or(model)
}

impl ModelConfig {
    /// What the user reads for it: what its entry says, or its maker's name for it, or else its
    /// provider's id.
    pub fn called(&self) -> &str {
        self.title.as_deref().unwrap_or_else(|| called(&self.model))
    }

    /// The words for how much it thinks that it takes, as far as that is known.
    pub fn efforts(&self) -> Option<&'static [Effort]> {
        Row::anywhere(&self.model)?.efforts.as_deref()
    }

    /// How much a model of this name thinks where its entry does not say; none for one of no known family.
    pub fn usual_effort(model: &str) -> Option<Effort> {
        family(model)?.effort
    }

    /// With what the app knows of the model in each field the configuration leaves out: its
    /// prices, from the shipped list (`prices.json`), and how models of its family are used
    /// (`models.json`), told by the provider's id of the model.
    pub fn with_profile(mut self) -> Self {
        self.prices = self.prices.or_else(|| self.listed_prices());
        let Some(family) = family(&self.model) else {
            return self;
        };
        self.observation = self.observation.or(family.observation);
        self.points = self.points.or(family.points);
        self.effort = self.effort.or(family.effort);
        if let Some(mut extra) = family.extra.clone() {
            // The entry's own goes over it, field by field.
            merge(&mut extra, self.extra.take().unwrap_or_else(|| json!({})));
            self.extra = Some(extra);
        }
        self.ask = self.ask.or_else(|| family.ask.clone());
        self.answer = self.answer.or_else(|| family.answer.clone());
        self.ask_extra = self.ask_extra.or_else(|| family.ask_extra.clone());
        self.instruction = self.instruction.or_else(|| family.instruction.clone());
        self.lines = self.lines.or_else(|| family.lines.clone());
        self
    }
}
