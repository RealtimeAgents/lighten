//! How a model is used where it is picked: the same model sees the picture alone in one place, and
//! thinks long in another. Wherever the name of a model may stand in a file there may stand
//!
//! ```json
//! {"model": "terra", "observation": "screenshot", "effort": "high", "fast": true}
//! ```
//!
//! Whoever works with models knows each by one name, and so a model that is used in a way of its own
//! is one more model to them, `terra (screenshot, high, fast)`. That name is made here
//! ([`by_name`]), and what it stands for is made of it here ([`Used::of`]): nobody between needs to
//! know of it.

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value, json};

use crate::config::{Effort, ModelConfig, Observation};
use crate::faster::Faster;

/// A model, and what is said of how it is used. What is not is as its entry has it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Used {
    pub model: String,
    /// [`ModelConfig::observation`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observation: Option<Observation>,
    /// [`ModelConfig::effort`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    /// Asked for faster answers, where its provider has them ([`Faster`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fast: Option<bool>,
}

/// The fields that say how.
pub const HOW: [&str; 3] = ["observation", "effort", "fast"];
const MODEL: &str = "model";
/// How a name says of `fast` that it is on, and off.
const PACE: [(bool, &str); 2] = [(true, "fast"), (false, "not fast")];

impl Used {
    /// The one name it is known by: the model's, when nothing is said of how it is used.
    pub fn name(&self) -> String {
        let observation = self.observation.map(|observation| word(&observation));
        let effort = self.effort.map(|effort| effort.word().to_owned());
        let pace = |fast: bool| PACE.iter().find(|(on, _)| *on == fast);
        let fast = self.fast.and_then(pace).map(|(_, word)| (*word).to_owned());
        let how: Vec<_> = [observation, effort, fast].into_iter().flatten().collect();
        match how.is_empty() {
            true => self.model.clone(),
            false => format!("{} ({})", self.model, how.join(", ")),
        }
    }

    /// What a name stands for that says how a model is used, and nothing of any other.
    pub fn of(name: &str) -> Option<Self> {
        let (model, how) = name.strip_suffix(')')?.rsplit_once(" (")?;
        let mut used = Self {
            model: model.into(),
            observation: None,
            effort: None,
            fast: None,
        };
        for word in how.split(", ") {
            let read = || Value::from(word);
            if let Ok(observation) = serde_json::from_value(read()) {
                used.observation = Some(observation);
            } else if let Ok(effort) = serde_json::from_value(read()) {
                used.effort = Some(effort);
            } else {
                used.fast = Some(PACE.iter().find(|(_, pace)| *pace == word)?.0);
            }
        }
        Some(used)
    }

    /// The model a name is of.
    pub fn model_of(name: &str) -> &str {
        match Self::of(name) {
            Some(used) => &name[..used.model.len()],
            None => name,
        }
    }
}

fn word(of: &impl Serialize) -> String {
    let word = serde_json::to_value(of).expect("a word");
    word.as_str().expect("a word").into()
}

/// `value`, a model's name or an object that has one, with how it is used in the name. An object that
/// says no more than that is the name alone.
pub fn by_name(value: Value) -> Result<Value, String> {
    let value = in_name(value)?;
    Ok(match value.as_object() {
        Some(one) if one.len() == 1 && one.contains_key(MODEL) => value[MODEL].clone(),
        _ => value,
    })
}

/// The same, but an object stays one: where a name by itself means something else.
pub fn in_name(value: Value) -> Result<Value, String> {
    let Value::Object(mut one) = value else {
        return Ok(value);
    };
    let mut used = Map::new();
    for name in HOW {
        used.extend(one.remove_entry(name));
    }
    if let (false, Some(model)) = (used.is_empty(), one.get(MODEL)) {
        used.insert(MODEL.into(), model.clone());
        let used: Used = serde_json::from_value(used.into()).map_err(|e| e.to_string())?;
        one.insert(MODEL.into(), used.name().into());
    }
    Ok(one.into())
}

/// The other way round: as a file has it.
pub fn written(value: Value) -> Value {
    match value {
        Value::String(name) => match Used::of(&name) {
            Some(used) => json!(used),
            None => name.into(),
        },
        Value::Object(mut one) => {
            if let Some(used) = one.get(MODEL).and_then(Value::as_str).and_then(Used::of)
                && let Value::Object(used) = json!(used)
            {
                one.extend(used);
            }
            one.into()
        }
        other => other,
    }
}

/// For a field that is the name of a model or nothing.
pub fn read<'de, D: Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    let Some(value) = Option::<Value>::deserialize(from)? else {
        return Ok(None);
    };
    match by_name(value).map_err(D::Error::custom)? {
        Value::String(name) => Ok(Some(name)),
        _ => Err(D::Error::custom("it takes the name of a model")),
    }
}

/// See [`read`].
pub fn write<S: Serializer>(name: &Option<String>, to: S) -> Result<S::Ok, S::Error> {
    let name = name.as_deref().map(|name| written(name.into()));
    name.serialize(to)
}

impl ModelConfig {
    /// The entry of this model used so.
    pub fn used(&self, used: &Used) -> Result<Self, String> {
        let mut entry = Self {
            name: used.name(),
            observation: used.observation.or(self.observation),
            effort: used.effort.or(self.effort),
            ..self.clone()
        };
        if let Some(fast) = used.fast {
            let tier = Faster::of(self.provider, &self.base_url);
            match tier {
                Some(tier) => entry.extra = tier.asked(self.extra.as_ref(), fast),
                // As usual is all there is.
                None if !fast => {}
                None => return Err(format!("{} has no fast mode.", self.name)),
            }
        }
        Ok(entry)
    }
}
