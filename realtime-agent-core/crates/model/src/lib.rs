//! Calling a model: one request, one streamed reply.
//!
//! The core asks through [`Model`] and reads [`Event`]s as they arrive; it never sees which
//! provider or library is behind it. Dropping the stream cancels the request.

mod accounts;
mod address;
mod archive;
mod ask;
mod breakpoints;
mod chatgpt;
mod client;
mod computer_use;
mod config;
mod connections;
mod decisions;
mod faster;
mod gemini_live;
pub mod keys;
mod lines;
mod lists;
mod live;
mod openai_live;
mod passwords;
mod prices;
mod profiles;
mod realtime;
mod record;
mod said;
mod servers;
pub mod used;

pub use accounts::{Account, LetsIn, Lists, Pays};
pub use address::{Address, NoList};
pub use archive::Archive;
pub use ask::{Answer, Answering, Kind, Question, Questions, Thresholds, Told, Verdict, in_a_word};
pub use breakpoints::Marks;
pub use chatgpt::{ChatGpt, DeviceCode, SecretStore};
pub use client::{RigModel, merge};
pub use config::{
    CachedPrices, Effort, KindPrices, Limits, LineForm, ModelConfig, Observation, PointsConfig,
    Prices, Provider,
};
pub use faster::{Faster, Pace};
pub use lists::{Listed, Plan, With};
pub use live::{LiveIn, LiveOut, LiveSession, LiveSetup, LiveTool};
pub use passwords::{Hides, Passwords};
pub use prices::{Known, Source, known_at, known_of};
pub use profiles::{Cost, Said, Speed, called, is_unfit};
pub use servers::Servers;

use std::pin::Pin;
use std::sync::LazyLock;
use std::time::Duration;

use bytes::Bytes;
use futures_core::Stream;
use ra_words::Wording;
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

/// What is sent: the instructions, then the conversation so far, oldest first.
///
/// The last turn is the newest. The instructions and the turns before it are what the next
/// request is expected to begin with, unchanged: a provider that caches prompts only where it is
/// told to (Anthropic, and OpenAI from GPT-5.6 on, also through OpenRouter) is told to cache up to
/// there.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub system: String,
    pub turns: Vec<Turn>,
    pub max_output_tokens: u32,
    /// How much it is to think; without it, what is set for the model ([`ModelConfig::effort`]). A
    /// model of a session, not reached by HTTP requests, has no such setting.
    pub effort: Option<Effort>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Turn {
    pub role: Role,
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Text(String),
    /// A JPEG image.
    Jpeg(Bytes),
}

/// One step of a reply, with the time it happened on this machine.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The request was handed to the network.
    Sent { at: Instant },
    /// The response's first bytes arrived.
    FirstByte { at: Instant },
    /// A piece of the reply's text.
    Text { delta: String, at: Instant },
    /// The reply ended; nothing follows.
    End {
        at: Instant,
        stop: Stop,
        usage: Option<Usage>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// The model finished.
    Complete,
    /// The reply reached `max_output_tokens`.
    Length,
    /// The provider's filter cut it.
    Filtered,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Usage {
    pub input_tokens: u64,
    /// The part of `input_tokens` read from the provider's cache.
    pub cached_input_tokens: u64,
    pub output_tokens: u64,
    /// As the provider reported it, or from the model's prices; absent when neither is known.
    pub cost_usd: Option<f64>,
}

/// A request that failed, with what had arrived before it did.
#[derive(Debug, Clone, PartialEq)]
pub struct Error {
    pub kind: ErrorKind,
    pub detail: Wording,
    /// The HTTP status, when there was a response.
    pub status: Option<u16>,
    /// How long the provider says to wait before it is asked again, when it says so.
    pub wait: Option<Duration>,
    /// What the provider says went wrong, in its own words: the message in the body of its
    /// response, else the status. Absent when it said nothing.
    pub message: Option<Wording>,
}

/// A limit counted per minute is back by then, and often much sooner than the provider says: up to
/// here the time it names changes nothing, and the model is asked again as after any failure.
const LONG_WAIT: Duration = Duration::from_secs(120);

impl Error {
    /// A failure of which `detail` says everything.
    pub fn new(kind: ErrorKind, detail: impl Into<Wording>) -> Self {
        Self {
            kind,
            detail: detail.into(),
            status: None,
            wait: None,
            message: None,
        }
    }

    /// Whether the same request a moment later would fail the same way: the server cannot be
    /// reached, refuses the key or the request, wants money first, has no memory for the model, or names a long wait. The statuses that ask for
    /// another try (408, 409) are no such refusal.
    pub fn lasts(&self) -> bool {
        match self.kind {
            _ if self.long_wait().is_some() || self.says(&REFUSALS.quota) => true,
            ErrorKind::Server => self.says(&REFUSALS.memory),
            ErrorKind::Unreachable | ErrorKind::SignedOut => true,
            ErrorKind::Refused => !matches!(self.status, Some(408 | 409)),
            _ => false,
        }
    }

    /// How long the provider wants to be left alone, when that is more than [`LONG_WAIT`].
    pub fn long_wait(&self) -> Option<Duration> {
        self.wait.filter(|wait| *wait > LONG_WAIT)
    }
}

/// The kinds of failure that have another way out each for the user ([`Error::trouble`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trouble {
    /// The provider does not accept the key.
    Key,
    /// Nobody is signed in with the ChatGPT plan any more.
    SignedOut,
    /// The plan's limit is used up, or there is no money on the account.
    Quota,
    /// There is no way to its server: no network, or the server is not there.
    Unreachable,
    /// Somebody on the way answered in its place, or it does not serve the place the request came
    /// from: a proxy, a VPN, the network of a hotel or a company.
    Blocked,
    /// It is overloaded, says to slow down, or did not answer in time.
    Busy,
    /// The code of a sign-in was not entered in time. Only a sign-in finds this out.
    Expired,
    /// The ChatGPT account has no plan that is paid. Only a check finds this out, and the next.
    NoPlan,
    /// Its server has no model of this name.
    NoModel,
    /// Its server has no list of its models at this address.
    NoList,
    /// Its server is not spoken with in this way ([`ModelConfig::provider`]).
    Format,
    /// The model takes no pictures, and was said to.
    NoPictures,
    /// The model has less room for what it is told than that takes: its context is too short.
    Context,
    /// The computer its server runs on has not enough memory for the model.
    Memory,
    /// The model thinks and comes to no answer, also with room for it. Only a check finds this out.
    Thinks,
    Other,
}

/// What providers say in an error whose status does not tell what is wrong: data, in
/// `refusals.json`, which says what each field is.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Refusals {
    #[serde(rename = "about")]
    _about: IgnoredAny,
    key: Vec<String>,
    quota: Vec<String>,
    expired: Vec<String>,
    blocked: Vec<String>,
    context: Vec<String>,
    memory: Vec<String>,
}

static REFUSALS: LazyLock<Refusals> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../refusals.json")).expect("the shipped file reads")
});

/// Whether an answer says that there is no money for what was asked, which no waiting changes.
pub(crate) fn wants_money(body: &str) -> bool {
    let body = body.to_lowercase();
    REFUSALS.quota.iter().any(|word| body.contains(word))
}

impl Error {
    /// What kept a sign-in from ending ([`ChatGpt::sign_in`]).
    pub fn sign_in_trouble(&self) -> Trouble {
        match (self.kind, self.trouble(false)) {
            _ if self.says(&REFUSALS.expired) => Trouble::Expired,
            // Its own words say it: not a key, and nothing the user could sign in to again.
            (_, Trouble::Key | Trouble::SignedOut) => Trouble::Other,
            (ErrorKind::Timeout, _) => Trouble::Expired,
            (_, trouble) => trouble,
        }
    }

    fn says(&self, words: &[String]) -> bool {
        // The detail is cut short where an answer is long.
        let said = [Some(&self.detail), self.message.as_ref()]
            .into_iter()
            .flatten();
        let said: Vec<String> = said.map(|text| text.to_lowercase()).collect();
        (words.iter()).any(|word| said.iter().any(|text| text.contains(word.as_str())))
    }

    /// What stands in the way; `plan` when the model is paid by a plan somebody signs in with.
    pub fn trouble(&self, plan: bool) -> Trouble {
        // A web page, where a provider answers in JSON: of somebody between here and there.
        let strange = || {
            let said = self.message.as_deref();
            said.is_some_and(|said| said.starts_with("HTTP ")) && self.detail.contains('<')
        };
        match (self.kind, self.status) {
            _ if self.long_wait().is_some() => Trouble::Quota,
            _ if self.says(&REFUSALS.blocked) => Trouble::Blocked,
            _ if self.says(&REFUSALS.quota) => Trouble::Quota,
            (ErrorKind::Refused, _) if self.says(&REFUSALS.context) => Trouble::Context,
            (ErrorKind::Refused | ErrorKind::Server, _) if self.says(&REFUSALS.memory) => {
                Trouble::Memory
            }
            (_, Some(402)) => Trouble::Quota,
            (ErrorKind::SignedOut, _) => Trouble::SignedOut,
            (_, Some(300..=399 | 407 | 511)) => Trouble::Blocked,
            (ErrorKind::Refused, Some(403)) if strange() => Trouble::Blocked,
            (ErrorKind::Refused, Some(401 | 403)) if plan => Trouble::SignedOut,
            (ErrorKind::Refused, Some(401 | 403)) => Trouble::Key,
            (ErrorKind::Refused, _) if self.says(&REFUSALS.key) => Trouble::Key,
            // One that broke off says the same of the way to it.
            (ErrorKind::Unreachable | ErrorKind::Network, _) => Trouble::Unreachable,
            (ErrorKind::RateLimited | ErrorKind::Server | ErrorKind::Timeout, _) => Trouble::Busy,
            (ErrorKind::Refused | ErrorKind::Protocol, _) => Trouble::Other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// No connection could be made: there is no network, the server's name is not known, nothing
    /// listens at its address.
    Unreachable,
    /// The connection broke.
    Network,
    /// Nothing arrived within the time allowed.
    Timeout,
    /// The provider refused: bad key, bad request, no credit.
    Refused,
    /// Nobody is signed in with the plan the model is paid by.
    SignedOut,
    /// The provider says to slow down.
    RateLimited,
    /// The provider failed.
    Server,
    /// The response could not be read.
    Protocol,
}

pub type Reply = Pin<Box<dyn Stream<Item = Result<Event, Error>> + Send>>;

pub trait Model: Send + Sync {
    /// The name records and prompts use for this model.
    fn name(&self) -> &str;

    /// What the user reads for it ([`ModelConfig::called`]).
    fn called(&self) -> &str {
        self.name()
    }

    /// Its provider's name for it ([`ModelConfig::model`]).
    fn id(&self) -> &str {
        self.name()
    }

    /// Whether it is paid by a plan somebody signs in with, and reads no key.
    fn by_plan(&self) -> bool {
        false
    }

    /// What its configuration says it is shown of the screen ([`ModelConfig::observation`]);
    /// `None` when that says nothing.
    fn observation(&self) -> Option<Observation> {
        None
    }

    /// How its configuration says it writes points ([`ModelConfig::points`]); `None` when that says
    /// nothing.
    fn points(&self) -> Option<PointsConfig> {
        None
    }

    /// How much its configuration has it think ([`ModelConfig::effort`]); `None` when that says
    /// nothing, and it may be that it cannot be told to.
    fn effort(&self) -> Option<Effort> {
        None
    }

    /// What its configuration has an agent of it told besides ([`ModelConfig::instruction`]).
    fn instruction(&self) -> Option<&str> {
        None
    }

    /// What its tokens cost, when its configuration says ([`ModelConfig::prices`]).
    fn prices(&self) -> Option<Prices> {
        None
    }

    /// Sends the request. The stream yields `Sent` first and `End` or an error last; it never
    /// retries, but for a request refused with what it says about the prompt cache, before the
    /// service has answered any: that one goes again at once without. Dropping it cancels the
    /// request.
    fn stream(&self, request: Request) -> Reply;

    /// Sends the request as [`Model::stream`] does, where it asks the model for a point on a
    /// picture: with what its configuration adds to such a question ([`ModelConfig::ask_extra`]).
    fn point(&self, request: Request) -> Reply {
        self.stream(request)
    }

    /// Puts typed questions about the same evidence. A model that answers in words is sent
    /// [`Questions::words`] as [`Model::stream`] sends it; a decision model, the questions
    /// themselves. The reply is one as [`Model::stream`] gives, with the answers in it.
    fn ask(&self, questions: Questions) -> Answering {
        ask::in_words(self.stream(questions.words), questions.questions.len())
    }

    /// Opens what the model's requests go over, so that the first does not wait for it: for a
    /// model reached by HTTP, a connection to its server, by a request that carries no key and
    /// asks no model. Returns at once; a warm-up that fails changes nothing. Called on a tokio
    /// runtime.
    fn warm(&self) {}

    /// Opens a session that streams both ways: microphone audio and frames in, voice, words and
    /// tool calls out, for as long as it is kept. Only a model of a provider with such sessions
    /// has one. Called on a tokio runtime, which runs the session.
    fn live(&self, _setup: LiveSetup) -> Result<LiveSession, Error> {
        Err(Error::new(
            ErrorKind::Refused,
            format!("the model `{}` has no live sessions", self.name()),
        ))
    }
}
