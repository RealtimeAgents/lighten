//! The messages between the app's pages and the app (docs/code/bridge.md, "Messages").

use ra_words::Wording;
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// Why a method did nothing, for the page: its kind and words for the user.
#[derive(Debug, Clone, PartialEq)]
pub struct Refused {
    pub code: &'static str,
    pub message: Wording,
}

impl Refused {
    pub fn invalid(message: impl Into<Wording>) -> Self {
        Self {
            code: "invalid",
            message: message.into(),
        }
    }

    /// The system or a file refused, as it said.
    pub fn failed(message: impl Into<Wording>) -> Self {
        Self {
            code: "failed",
            message: message.into(),
        }
    }

    /// A method of the protocol that this build does not have.
    pub fn unavailable(message: impl Into<Wording>) -> Self {
        Self {
            code: "unavailable",
            message: message.into(),
        }
    }

    pub fn unknown(method: &str) -> Self {
        Self {
            code: "unknown",
            message: format!("There is no method called {method}.").into(),
        }
    }
}

pub type Answer = Result<Value, Refused>;

#[derive(Debug, Clone, Deserialize)]
pub struct Request {
    pub id: u64,
    pub method: String,
    #[serde(default)]
    pub params: Map<String, Value>,
}

impl Request {
    /// None for a text that is no request: there is no id to answer under.
    pub fn read(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok()
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        self.params.get(name)?.as_str()
    }

    pub fn answered(&self, answer: Answer) -> Value {
        match answer {
            Ok(result) => json!({"id": self.id, "result": result}),
            Err(Refused { code, message }) => {
                json!({"id": self.id, "error": {"code": code, "message": message.shown()}})
            }
        }
    }
}

pub fn event(name: &str, data: Value) -> Value {
    json!({"event": name, "data": data})
}

/// The script that hands a page one message.
pub fn receive(message: &Value) -> String {
    // A text in a text: what the page's `receive` reads is JSON again.
    let text = Value::from(message.to_string()).to_string();
    // Legal in JSON, and the end of a line in a script of an older engine.
    let text = text
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    format!("window.raBridge.receive({text})")
}
