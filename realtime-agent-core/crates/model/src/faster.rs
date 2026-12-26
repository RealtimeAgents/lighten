//! Which providers answer sooner when they are asked to and paid more: data, in `faster.json`,
//! which says what each field is.

use std::sync::LazyLock;

use ra_words::Wording;
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::config::{ModelConfig, Prices, Provider};

static TIERS: LazyLock<Vec<Faster>> = LazyLock::new(|| {
    let shipped: Shipped =
        serde_json::from_str(include_str!("../faster.json")).expect("the shipped file reads");
    shipped.tiers
});

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shipped {
    #[serde(rename = "about")]
    _about: IgnoredAny,
    tiers: Vec<Faster>,
}

/// How a provider is asked for faster answers.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Faster {
    providers: Vec<Provider>,
    #[serde(default)]
    address: Option<String>,
    /// The fields that ask for it, as [`ModelConfig::extra`] has them.
    pub extra: Map<String, Value>,
    #[serde(default)]
    price: Option<f64>,
    pub costs: Wording,
    #[serde(rename = "sources")]
    _sources: IgnoredAny,
}

/// Whether a model is asked for faster answers, for one whose provider has them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pace {
    pub on: bool,
    /// What it costs, in words for the user.
    #[serde(serialize_with = "ra_words::shown")]
    pub costs: Wording,
}

impl Faster {
    /// That of the provider a model is reached at, when it has one.
    pub fn of(provider: Provider, base_url: &str) -> Option<&'static Self> {
        let address = base_url.split_once("://").map_or("", |(_, rest)| rest);
        TIERS.iter().find(|tier| {
            let there = (tier.address.as_ref()).is_none_or(|begins| {
                let rest = address.strip_prefix(begins.as_str());
                rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            });
            there && tier.providers.contains(&provider)
        })
    }

    /// `extra`, an entry's, that asks for them or does not.
    pub fn asked(&self, extra: Option<&Value>, on: bool) -> Option<Value> {
        let mut extra = extra
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        match on {
            true => extra.extend(self.extra.clone()),
            false => extra.retain(|field, _| !self.extra.contains_key(field)),
        }
        (!extra.is_empty()).then(|| extra.into())
    }

    fn is_on(&self, extra: Option<&Value>) -> bool {
        let has = |(field, value): (&String, &Value)| {
            extra.and_then(|extra| extra.get(field)) == Some(value)
        };
        self.extra.iter().all(has)
    }
}

impl ModelConfig {
    /// Whether it is asked for faster answers; none where its provider has no such thing.
    pub(crate) fn pace(&self) -> Option<Pace> {
        let tier = Faster::of(self.provider, &self.base_url)?;
        Some(Pace {
            on: tier.is_on(self.extra.as_ref()),
            costs: tier.costs.clone(),
        })
    }

    /// What a list says it costs, with what it costs more when it is asked for faster answers.
    pub(crate) fn at_its_pace(&self, prices: Prices) -> Prices {
        let tier = Faster::of(self.provider, &self.base_url);
        let tier = tier.filter(|tier| tier.is_on(self.extra.as_ref()));
        let times = tier.and_then(|tier| tier.price).unwrap_or(1.0);
        Prices {
            input: prices.input * times,
            cached_input: prices.cached_input * times,
            output: prices.output * times,
            ..prices
        }
    }
}
