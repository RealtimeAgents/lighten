//! The servers of models a user can give the address of, and the ways to speak with them: data, in
//! `servers.json`, which says what each field is.

use std::sync::LazyLock;

use ra_words::Wording;
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::config::Provider;

static SHIPPED: LazyLock<Shipped> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../servers.json")).expect("the shipped file reads")
});

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shipped {
    #[serde(rename = "about")]
    _about: IgnoredAny,
    #[serde(flatten)]
    offered: Servers,
    near_limits: Value,
    thinking_room: u32,
    asked_for: Vec<String>,
    ends: Vec<String>,
}

/// What the pages offer. As JSON its words are in the user's language.
#[derive(Debug, Deserialize, Serialize)]
pub struct Servers {
    servers: Vec<Server>,
    formats: Vec<Format>,
    checks: Vec<Format>,
    context: u32,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Server {
    id: String,
    #[serde(serialize_with = "ra_words::shown")]
    title: Wording,
    providers: Vec<Provider>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    address: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    example: Option<String>,
    #[serde(serialize_with = "ra_words::shown")]
    info: Wording,
    #[serde(default)]
    own_row: bool,
    #[serde(default)]
    wants_key: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    own_names: Option<OwnNames>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    suggests: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct OwnNames {
    #[serde(serialize_with = "ra_words::shown")]
    title: Wording,
    #[serde(serialize_with = "ra_words::shown")]
    example: Wording,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Format {
    provider: Provider,
    #[serde(serialize_with = "ra_words::shown")]
    title: Wording,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    address: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    address_has: Option<String>,
}

impl Servers {
    pub fn offered() -> &'static Self {
        &SHIPPED.offered
    }

    /// What an entry of `models` made for a server that is spoken with so has as its `extra`.
    pub fn extra(provider: Provider) -> Option<Value> {
        let room = json!({"options": {"num_ctx": SHIPPED.offered.context}});
        (provider == Provider::Ollama).then_some(room)
    }

    /// What such an entry's `extra` has besides for a model that thinks before it writes, so that a reply
    /// has room for both: the most tokens of one, in the field its server reads.
    pub fn thinking_room(provider: Provider) -> Value {
        let room = SHIPPED.thinking_room;
        match provider {
            Provider::Ollama => json!({"options": {"num_predict": room}}),
            Provider::OpenaiResponses => json!({"max_output_tokens": room}),
            _ => json!({"max_tokens": room}),
        }
    }

    /// The `limits` of one made for a server on this computer or in the same network.
    pub fn near_limits() -> &'static Value {
        &SHIPPED.near_limits
    }
}

/// What a request adds to an address by itself.
pub(crate) fn asked_for() -> &'static [String] {
    &SHIPPED.asked_for
}

/// What an address can be missing at its end.
pub(crate) fn ends() -> &'static [String] {
    &SHIPPED.ends
}
