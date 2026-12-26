//! Who answers a short question of the session's, as a configuration names them.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use ra_model::{Model, Thresholds, used};
use serde::de::{Deserializer, Error as _};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Ability, Sure, Typed, Votes};

/// The models that are asked, and when their answer counts. In a file it is a model's name, or
/// `{"ask": ["NAME", "OTHER"], "votes": 2, "sure": 0.8, "wait_ms": 3000}` with what is not to be
/// as usual. Each may be a decision model ([`ra_model::Provider::decides`]) or one that answers
/// in words, in the cloud or on this machine.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AskConfig {
    /// By their names among the session's models; several are asked at once.
    pub ask: Vec<String>,
    /// How many of them have to give the same answer. Left out: more than half.
    pub votes: usize,
    /// How sure a model has to be of its answer, from 0 to 1, for it to count. Left out: 0.7, as
    /// for a yes ([`Thresholds`]).
    pub sure: f64,
    /// How long there is for the answer; after that it is as if nobody had been asked. Left out:
    /// 5000.
    pub wait_ms: u64,
}

impl AskConfig {
    /// These, with everything else left out.
    pub fn of(ask: impl IntoIterator<Item = impl Into<String>>) -> Self {
        let ask: Vec<String> = ask.into_iter().map(Into::into).collect();
        Self {
            votes: ask.len() / 2 + 1,
            ask,
            sure: Thresholds::default().yes,
            wait_ms: 5000,
        }
    }

    /// As a file has it: a model's name where nothing else is said.
    pub(crate) fn short(&self) -> Value {
        match &self.ask[..] {
            [one] if *self == Self::of([one]) => used::written(json!(one)),
            _ => {
                let mut whole = json!(self);
                let ask = self.ask.iter().map(|one| used::written(json!(one)));
                whole["ask"] = ask.collect();
                whole
            }
        }
    }

    pub(crate) fn wait(&self) -> Duration {
        Duration::from_millis(self.wait_ms)
    }

    /// Why it cannot work, in words for the user.
    pub(crate) fn check(&self) -> Result<(), String> {
        let n = self.ask.len();
        if n == 0 {
            return Err("`ask` names no model".into());
        }
        if !(1..=n).contains(&self.votes) {
            return Err(format!("`votes` takes 1 to {n}, as many as are asked"));
        }
        if !(0.0..=1.0).contains(&self.sure) {
            return Err(format!("`sure` ({}) must be from 0 to 1", self.sure));
        }
        if self.wait_ms == 0 {
            return Err("`wait_ms` must be at least 1".into());
        }
        Ok(())
    }

    /// The way to them; an error when one is not among `models`.
    pub(crate) fn ability(
        &self,
        models: &HashMap<String, Arc<dyn Model>>,
    ) -> Result<Arc<dyn Ability>, String> {
        self.check()?;
        let one = |name: &String| -> Result<Arc<dyn Ability>, String> {
            let model = models.get(name).cloned();
            let model = model
                .ok_or_else(|| format!("the model `{name}` is not among the session's models"))?;
            let thresholds = Thresholds::default();
            Ok(Arc::new(Sure {
                of: Arc::new(Typed { model, thresholds }),
                least: self.sure,
            }))
        };
        let mut of: Vec<_> = self.ask.iter().map(one).collect::<Result<_, _>>()?;
        Ok(match of.len() {
            1 => of.remove(0),
            _ => Arc::new(Votes {
                of,
                need: self.votes,
            }),
        })
    }
}

impl<'de> Deserialize<'de> for AskConfig {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Written {
            ask: Value,
            votes: Option<usize>,
            sure: Option<f64>,
            wait_ms: Option<u64>,
        }
        let by_name = |value| used::by_name(value).map_err(D::Error::custom);
        let written = match by_name(Value::deserialize(from)?)? {
            name @ Value::String(_) => Written {
                ask: name,
                votes: None,
                sure: None,
                wait_ms: None,
            },
            more => serde_json::from_value(more).map_err(D::Error::custom)?,
        };
        let ask: Value = match written.ask {
            Value::Array(all) => all.into_iter().map(by_name).collect::<Result<_, _>>()?,
            one => Value::Array(vec![by_name(one)?]),
        };
        let ask: Vec<String> = serde_json::from_value(ask)
            .map_err(|_| D::Error::custom("`ask` takes a model's name, or a list of them"))?;
        let usual = Self::of(ask);
        let asked = Self {
            votes: written.votes.unwrap_or(usual.votes),
            sure: written.sure.unwrap_or(usual.sure),
            wait_ms: written.wait_ms.unwrap_or(usual.wait_ms),
            ..usual
        };
        asked.check().map_err(D::Error::custom)?;
        Ok(asked)
    }
}
