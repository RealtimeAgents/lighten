//! What goes between the two processes: messages of JSON-RPC 2.0, one a line, both ways. Two
//! members are added to them: `blobs`, how many bytes of each picture follow the line, which has
//! `{"blob": 0}` where the first belongs; and `settle`, given back in a `settled` once all that
//! the message set off in the file's code has been done. A request is broken off with LSP's
//! `$/cancelRequest`.

use std::borrow::Cow;
use std::time::Duration;

use bytes::Bytes;
use ra_model::ErrorKind;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt};

/// It goes up when one of the two could misunderstand the other.
pub(crate) const PROTOCOL: u32 = 1;

pub(crate) const CANCEL: &str = "$/cancelRequest";

/// Two of the errors are answers: it was not done, and why; a model did not answer, and why. With
/// any other the file's code failed.
pub(crate) const REFUSED: i32 = -32001;
pub(crate) const NO_ANSWER: i32 = -32002;

/// The most bytes of pictures with one message: far more than a request to a model may have.
const MOST_BYTES: usize = 64 << 20;

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Message {
    jsonrpc: Cow<'static, str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<Cow<'static, str>>,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub params: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Error>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settle: Option<Settle>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    blobs: Vec<usize>,
    #[serde(skip)]
    pub pictures: Vec<Bytes>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Error {
    pub code: i32,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Raised>,
}

/// Where the file raised it, or what it is of.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Raised {
    pub line: Option<u32>,
    /// The name of the file, when there are several.
    #[serde(default)]
    pub file: Option<String>,
    /// Of an answer that did not come.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
}

/// How a model's request failed. The file's code gives it back with the answer that did not come, and
/// the session does what it does for a model of its own: it waits for a network, say.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Failure {
    pub kind: ErrorKind,
    #[serde(default)]
    pub status: Option<u16>,
    /// How long the provider says to wait.
    #[serde(default)]
    pub wait_s: Option<u64>,
    #[serde(default)]
    pub detail: String,
}

impl From<&ra_model::Error> for Failure {
    fn from(error: &ra_model::Error) -> Self {
        Self {
            kind: error.kind,
            status: error.status,
            wait_s: error.wait.map(|wait| wait.as_secs()),
            detail: error.detail.to_string(),
        }
    }
}

/// What is told once the file's code has done what a message set off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Settle {
    pub call: u64,
    pub token: u64,
}

impl Error {
    /// The request of a model that did not answer, as the file's code says it.
    pub fn failed(self) -> ra_model::Error {
        let failure = self.data.and_then(|data| data.failure);
        match failure {
            None => ra_model::Error::new(ErrorKind::Refused, self.message),
            Some(failure) => ra_model::Error {
                status: failure.status,
                wait: failure.wait_s.map(Duration::from_secs),
                message: Some(self.message.into()),
                ..ra_model::Error::new(failure.kind, failure.detail)
            },
        }
    }

    pub fn new(code: i32, why: impl Into<String>) -> Self {
        Self {
            code,
            message: why.into(),
            data: None,
        }
    }
}

/// The pictures that go with a message, each once.
#[derive(Debug, Default)]
pub(crate) struct Pictures(pub Vec<Bytes>);

impl Pictures {
    pub fn put(&mut self, picture: &Bytes) -> Value {
        let same = |one: &Bytes| one.as_ptr() == picture.as_ptr() && one.len() == picture.len();
        let at = self.0.iter().position(same).unwrap_or_else(|| {
            self.0.push(picture.clone());
            self.0.len() - 1
        });
        json!({ "blob": at })
    }
}

/// The place of a picture among those that came with the message.
#[derive(Debug, Clone, Copy, Deserialize)]
pub(crate) struct Blob {
    blob: usize,
}

impl Blob {
    pub fn of(self, pictures: &[Bytes]) -> Result<Bytes, String> {
        let picture = pictures.get(self.blob).cloned();
        picture.ok_or_else(|| format!("there is no picture {}", self.blob))
    }
}

/// What came of something asked, and the pictures with it.
pub(crate) type Answer = Result<(Value, Vec<Bytes>), Error>;

impl Message {
    fn new() -> Self {
        Self {
            jsonrpc: "2.0".into(),
            id: None,
            method: None,
            params: Value::Null,
            result: None,
            error: None,
            settle: None,
            blobs: Vec::new(),
            pictures: Vec::new(),
        }
    }

    pub fn tells(method: &'static str, params: Value) -> Self {
        Self {
            method: Some(method.into()),
            params,
            ..Self::new()
        }
    }

    pub fn asks(id: u64, method: &'static str, params: Value) -> Self {
        Self {
            id: Some(id),
            ..Self::tells(method, params)
        }
    }

    pub fn answers(id: u64, answer: Answer) -> Self {
        let (result, error, pictures) = match answer {
            Ok((result, pictures)) => (Some(result), None, pictures),
            Err(error) => (None, Some(error), Vec::new()),
        };
        Self {
            id: Some(id),
            result,
            error,
            pictures,
            ..Self::new()
        }
    }

    pub fn with(self, pictures: Pictures) -> Self {
        Self {
            pictures: pictures.0,
            ..self
        }
    }

    pub fn settled(self, settle: Settle) -> Self {
        Self {
            settle: Some(settle),
            ..self
        }
    }

    /// The line, its end with it. The pictures follow as they are.
    pub fn line(&mut self) -> Vec<u8> {
        self.blobs = self.pictures.iter().map(Bytes::len).collect();
        let mut line = serde_json::to_vec(self).expect("a message is JSON");
        line.push(b'\n');
        line
    }

    /// The next one; `None` at the end. An error says what came instead.
    pub async fn read(from: &mut (impl AsyncBufRead + Unpin)) -> Result<Option<Self>, String> {
        let gone = |error: std::io::Error| error.to_string();
        let mut line = Vec::new();
        if from.read_until(b'\n', &mut line).await.map_err(gone)? == 0 {
            return Ok(None);
        }
        let mut message: Self = serde_json::from_slice(&line).map_err(|error| error.to_string())?;
        let bytes = message
            .blobs
            .iter()
            .fold(0, |sum: usize, one| sum.saturating_add(*one));
        if bytes > MOST_BYTES {
            return Err("its pictures are too large".into());
        }
        for size in &message.blobs {
            let mut picture = vec![0; *size];
            from.read_exact(&mut picture).await.map_err(gone)?;
            message.pictures.push(picture.into());
        }
        Ok(Some(message))
    }
}

/// The parameters of a message as what they are to be.
pub(crate) fn read<T: DeserializeOwned>(params: Value) -> Result<T, String> {
    serde_json::from_value(params).map_err(|error| error.to_string())
}
