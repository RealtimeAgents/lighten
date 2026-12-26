//! [`Model`] on rig-core: one request, one streamed reply, and nothing resent but a request whose
//! marks for the prompt cache were refused.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use futures_core::Stream;
use futures_util::StreamExt;
use http::StatusCode;
use ra_words::{Wording, say};
use rig_core::completion::{CachePoint, CompletionRequest, Message};
use rig_core::message::{ImageMediaType, UserContent};
use rig_core::operation::Completion;
use rig_core::providers::anthropic::AnthropicConfig;
use rig_core::providers::chatgpt::DIALECT as CHATGPT;
use rig_core::providers::gemini::GeminiConfig;
use rig_core::providers::ollama::OllamaConfig;
use rig_core::providers::openai::{OpenAIConfig, wire::Auth};
use rig_core::streaming::{Item, StreamEvent};
use rig_core::{DynModel, completion::FinishReason};
use rig_reqwest::ReqwestClient;
use tokio::time::Instant;

use crate::accounts::{Account, EffortIn};
use crate::address;
use crate::archive::{self, Archive};
use crate::ask::{self, Answering, Questions};
use crate::breakpoints::{Breakpoints, Marks};
use crate::chatgpt::ChatGpt;
use crate::computer_use::{ComputerUse, Reading};
use crate::config::{Effort, Limits, ModelConfig, Observation, PointsConfig, Prices, Provider};
use crate::connections::Counted;
use crate::decisions::{self, Form};
use crate::gemini_live::LiveModel;
use crate::lines::Forms;
use crate::profiles;
use crate::realtime::Realtime;
use crate::record::{Recording, Tape};
use crate::said;
use crate::{Error, ErrorKind, Event, Model, Part, Reply, Request, Role, Stop, Usage};

/// How long an idle connection is kept for the next request.
const KEPT_IDLE: Duration = Duration::from_secs(15 * 60);
/// How often an idle connection is checked: HTTP/2 pings, and TCP's own keep-alive.
const PING: Duration = Duration::from_secs(20);

/// A model reached through rig-core.
pub struct RigModel {
    shared: Arc<Shared>,
    /// Set for OpenAI's Realtime API, whose replies come over a session of its own.
    realtime: Option<Realtime>,
    /// A provider that keeps a session open across requests sends them there.
    live: Option<LiveModel>,
    /// The forms of its own that it writes commands in.
    forms: Option<Forms>,
}

pub(crate) struct Shared {
    pub config: ModelConfig,
    credential: Credential,
    pub http: ReqwestClient,
    archive: Option<Archive>,
    pub calls: AtomicU64,
    /// Gemini's computer-use model: the replies whose calls later requests answer.
    computer_use: Option<ComputerUse>,
    /// The ChatGPT backend keys its prompt cache on the session a request names; without one
    /// rig names a fresh session each time, so one for the life of the model.
    cache_key: String,
    /// How its requests say what to cache, once the service has answered one that said it so.
    marks: OnceLock<Marks>,
    /// The HTTP client under rig's, for the warm-up ([`Model::warm`]), which is no model request.
    raw: rig_reqwest::reqwest::Client,
    /// How many connections the client has opened so far: a request that opened none went on
    /// one already open, without the handshakes' round trips.
    pub connections: Arc<AtomicU64>,
}

/// What a request is sent with.
enum Credential {
    /// The key, read from the environment when the model was made; empty for a server that needs
    /// none, which is then sent no `Authorization` header.
    Key(String),
    /// A ChatGPT plan's sign-in, whose token may change between requests.
    ChatGpt(ChatGpt),
}

pub(crate) fn refused(detail: impl Into<Wording>) -> Error {
    Error::new(ErrorKind::Refused, detail)
}

impl RigModel {
    /// Finds the key under the name in `api_key_env` ([`crate::keys`]) and builds the HTTP
    /// client. An `openai_chat` or `ollama` model and a decision model may name none: a server on
    /// this machine needs no key. With `archive`, every call is written there after its reply is
    /// over. A `chatgpt` model signs in instead: [`RigModel::signed_in`] makes it.
    pub fn new(config: ModelConfig, archive: Option<Archive>) -> Result<Self, Error> {
        if config.provider == Provider::Chatgpt {
            return Err(refused(
                "a ChatGPT model signs in instead of reading a key, and was given no sign-in",
            ));
        }
        let key = match config.api_key_env.as_deref() {
            Some(name) => crate::keys::find(name)
                .ok_or_else(|| refused(say!("model.no_variable", variable = name)))?,
            None if matches!(config.provider, Provider::OpenaiChat | Provider::Ollama)
                || config.provider.decides() =>
            {
                String::new()
            }
            // A server of the user's own that speaks as they do.
            None if matches!(
                config.provider,
                Provider::OpenaiResponses | Provider::Anthropic
            ) && Account::of(&config).is_none() =>
            {
                String::new()
            }
            None => {
                return Err(refused(
                    "api_key_env names no environment variable to read the key from",
                ));
            }
        };
        Self::made(config, archive, Credential::Key(key))
    }

    /// A `chatgpt` model, sent with the sign-in `chatgpt` keeps, which is refreshed through it
    /// when it expires. Refused when no sign-in is kept.
    pub fn signed_in(
        config: ModelConfig,
        archive: Option<Archive>,
        chatgpt: ChatGpt,
    ) -> Result<Self, Error> {
        if config.provider != Provider::Chatgpt {
            return Err(refused(
                "only a model of the provider chatgpt signs in; this one reads a key",
            ));
        }
        if config.api_key_env.is_some() {
            return Err(refused(
                "a ChatGPT model signs in instead of reading a key: it takes no api_key_env",
            ));
        }
        if !chatgpt.is_signed_in()? {
            return Err(Error::new(
                ErrorKind::SignedOut,
                say!("model.not_signed_in"),
            ));
        }
        Self::made(config, archive, Credential::ChatGpt(chatgpt))
    }

    fn made(
        config: ModelConfig,
        archive: Option<Archive>,
        credential: Credential,
    ) -> Result<Self, Error> {
        // reqwest resends once by itself when an HTTP/2 server refuses a stream; a second request
        // the records never saw is what this layer exists to rule out.
        // A redirect would send the request, its screenshot and (to another host) some
        // providers' key headers a second time, to wherever the answer pointed: none is followed.
        if config.effort.is_some()
            && matches!(
                config.provider,
                Provider::OpenaiRealtime | Provider::GeminiLive | Provider::OpenaiLive
            )
        {
            return Err(refused(
                "effort is for models reached by HTTP requests, not for a session's model",
            ));
        }
        if config.effort.is_some() && config.provider.decides() {
            return Err(refused(
                "effort is for models that write their answers: a decision model does not reason",
            ));
        }
        let forms = Forms::of(config.lines.as_deref().unwrap_or_default()).map_err(refused)?;
        let connections = Arc::new(AtomicU64::new(0));
        // One connection is kept for the model's requests: a new one costs a TCP and a TLS
        // handshake, two or three round trips to the provider, before the request goes. reqwest
        // keeps an idle one 90 s by default and sends nothing on it meanwhile, so a pause between
        // two tasks lost it; HTTP/2's pings keep it open, and tell a dead one from an idle one.
        let mut builder = rig_reqwest::reqwest::Client::builder()
            .retry(rig_reqwest::reqwest::retry::never())
            .redirect(rig_reqwest::reqwest::redirect::Policy::none())
            .pool_idle_timeout(KEPT_IDLE)
            .http2_keep_alive_interval(PING)
            .http2_keep_alive_timeout(PING)
            .http2_keep_alive_while_idle(true)
            .tcp_keepalive(PING)
            .connector_layer(Counted(connections.clone()));
        if config.no_proxy {
            builder = builder.no_proxy();
        }
        let client = builder
            .build()
            .map_err(|error| refused(format!("the HTTP client could not be built: {error}")))?;
        // rig parses its model catalogue on first use, about 10 ms in a release build: pay it
        // here, not in the first reply.
        let _ = rig_core::catalog::Catalog::builtin();
        // Only a chatgpt model signs in: the providers with sessions of their own read a key.
        let key = || match &credential {
            Credential::Key(key) => key.clone(),
            Credential::ChatGpt(_) => unreachable!("only a chatgpt model signs in"),
        };
        let realtime = (config.provider == Provider::OpenaiRealtime)
            .then(|| Realtime::new(config.clone(), key(), archive.clone()))
            .transpose()?;
        let live = match config.provider {
            Provider::GeminiLive => Some(LiveModel::new(config.clone(), key())?),
            _ => None,
        };
        Ok(Self {
            realtime,
            live,
            forms,
            shared: Arc::new(Shared {
                cache_key: format!(
                    "realtime-agent-{}-{}-{}",
                    config.name,
                    std::process::id(),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |since| since.as_nanos())
                ),
                marks: OnceLock::new(),
                computer_use: (config.provider == Provider::GeminiComputerUse)
                    .then(ComputerUse::default),
                config,
                credential,
                raw: client.clone(),
                connections,
                http: ReqwestClient::from(client),
                calls: AtomicU64::new(archive.as_ref().map_or(0, archive::next_number)),
                archive,
            }),
        })
    }

    /// With every request marked so for the prompt cache, and none sent again without: to
    /// compare the ways.
    pub fn marking(self, marks: Marks) -> Self {
        let _ = self.shared.marks.set(marks);
        self
    }
}

impl Shared {
    /// How a request is to say what to cache, as far as its model and its configuration tell.
    fn marks(&self) -> Marks {
        let name = &self.config.model;
        let extra = self.config.extra.as_ref();
        // A configuration that says itself how to cache is not talked over.
        let ours = extra.is_none_or(|extra| extra.get("prompt_cache_options").is_none());
        let told = ours && profiles::caches_at_breakpoints(name);
        match self.config.provider {
            // OpenRouter names Anthropic's models `anthropic/…`; they cache only what is marked.
            Provider::OpenaiChat if name.starts_with("anthropic/") => Marks::Anthropic,
            Provider::OpenaiChat if told => Marks::Chat,
            Provider::OpenaiResponses | Provider::Chatgpt if told => Marks::Responses,
            _ => Marks::None,
        }
    }

    /// The key a model that reads one is sent with.
    pub fn key(&self) -> String {
        match &self.credential {
            Credential::Key(key) => key.clone(),
            Credential::ChatGpt(_) => unreachable!("only a chatgpt model signs in"),
        }
    }

    /// `account` is the ChatGPT account a signed-in token belongs to.
    fn model(
        &self,
        http: Recording<ReqwestClient>,
        key: &str,
        account: Option<&str>,
        marks: Marks,
    ) -> DynModel<Completion> {
        let (url, name) = (self.config.base_url.as_str(), &self.config.model);
        let http = Breakpoints { inner: http, marks };
        match self.config.provider {
            Provider::OpenaiChat => OpenAIConfig::new(key)
                .with_auth(Auth::OptionalBearer)
                .with_base_url(url)
                .connect(http)
                .chat(name)
                .erase(),
            Provider::OpenaiResponses => OpenAIConfig::new(key)
                .with_auth(Auth::OptionalBearer)
                .with_base_url(url)
                .connect(http)
                .responses(name)
                .erase(),
            Provider::Anthropic => AnthropicConfig::new(key)
                .with_base_url(url)
                .connect(http)
                .completion(name)
                .erase(),
            Provider::Ollama => OllamaConfig::new()
                .with_api_key(key)
                .with_base_url(address::of_ollama(url))
                .connect(http)
                .native_completion(name)
                .erase(),
            Provider::Gemini | Provider::GeminiComputerUse => GeminiConfig::new(key)
                .with_base_url(url)
                .connect(http)
                .completion(name)
                .erase(),
            Provider::OpenaiRealtime => {
                unreachable!(
                    "a realtime model streams over its own session, not through rig's HTTP models"
                )
            }
            Provider::GeminiLive => unreachable!("a Live model's requests go to its session"),
            Provider::OpenaiLive => unreachable!("one that is only talked with is asked nothing"),
            Provider::OpenaiDecisions | Provider::OpenrouterDecisions | Provider::Systemone => {
                unreachable!("a decision model takes questions, no request of rig's")
            }
            Provider::Chatgpt => {
                let mut config = OpenAIConfig::with_key(&CHATGPT, key).with_base_url(url);
                if let Some(account) = account {
                    config = config.with_account_id(account);
                }
                config.connect(http).responses(name).erase()
            }
        }
    }

    /// `more` is merged into the body last: what a pointing question adds.
    fn request(
        &self,
        request: &Request,
        more: Option<&serde_json::Value>,
    ) -> Result<CompletionRequest, Error> {
        // Some read it in another field than rig's OpenAI form writes: it goes in with `extra`, which
        // wins.
        let mut extra = self.config.extra.clone();
        let effort = request.effort.or(self.config.effort);
        let told = Account::of(&self.config).and_then(|account| account.effort);
        let own = match (told, effort) {
            (Some(EffortIn::Reasoning), Some(effort)) => {
                Some(serde_json::json!({"reasoning": {"effort": effort.word()}}))
            }
            (Some(EffortIn::Thinking), Some(Effort::None)) => {
                Some(serde_json::json!({"thinking": {"type": "disabled"}}))
            }
            _ => None,
        };
        let elsewhere = own.is_some();
        if let Some(mut params) = own {
            if let Some(extra) = extra {
                merge(&mut params, extra);
            }
            extra = Some(params);
        }
        if let Some(more) = more {
            merge(
                extra.get_or_insert_with(|| serde_json::json!({})),
                more.clone(),
            );
        }
        let mut rig_request = self.messages(request, extra)?;
        if let (Some(effort), false) = (effort, elsewhere) {
            rig_request.options.reasoning = Some(effort.into());
        }
        Ok(rig_request)
    }

    fn messages(
        &self,
        request: &Request,
        extra: Option<serde_json::Value>,
    ) -> Result<CompletionRequest, Error> {
        if let Some(computer_use) = &self.computer_use {
            return computer_use.request(request, extra);
        }
        let mut messages: Vec<Message> = request
            .turns
            .iter()
            .map(|turn| match turn.role {
                Role::User => Message::User {
                    content: turn
                        .parts
                        .iter()
                        .map(|part| match part {
                            Part::Text(text) => UserContent::text(text),
                            Part::Jpeg(bytes) => UserContent::image_raw(
                                bytes.to_vec(),
                                Some(ImageMediaType::JPEG),
                                None,
                            ),
                        })
                        .collect(),
                },
                Role::Assistant => Message::assistant(
                    turn.parts
                        .iter()
                        .filter_map(|part| match part {
                            Part::Text(text) => Some(text.as_str()),
                            Part::Jpeg(_) => None,
                        })
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
            })
            .collect();
        let last = messages
            .pop()
            .ok_or_else(|| Error::new(ErrorKind::Refused, "a request needs at least one turn"))?;
        let earlier = messages.len();
        let mut rig_request = CompletionRequest::new(last)
            .messages(messages)
            .preamble(&request.system)
            .max_tokens(u64::from(request.max_output_tokens))
            .additional_params(extra);
        // Anthropic caches only up to a marked block, at most four marks a request: the
        // instructions, and the end of the earlier turns, which the next request repeats. What
        // rig marks for no one else is marked in the body ([`Marks`]); the other providers cache
        // a repeated beginning by themselves.
        if self.config.provider == Provider::Anthropic {
            rig_request.cache_points = vec![CachePoint::System, CachePoint::Messages(earlier)];
        }
        if self.config.provider == Provider::Chatgpt {
            rig_request.options.cache_key = Some(self.cache_key.clone());
        }
        Ok(rig_request)
    }
}

/// `over` merged into `into`, object by object; elsewhere `over`'s value replaces.
pub fn merge(into: &mut serde_json::Value, over: serde_json::Value) {
    match (into, over) {
        (serde_json::Value::Object(into), serde_json::Value::Object(over)) => {
            for (key, value) in over {
                match into.get_mut(&key) {
                    Some(slot) => merge(slot, value),
                    None => {
                        into.insert(key, value);
                    }
                }
            }
        }
        (into, over) => *into = over,
    }
}

pub(crate) fn locked(tape: &Mutex<Tape>) -> Tape {
    tape.lock()
        .expect("no code panics while holding the tape")
        .clone()
}

/// The kind of a failure, from what the transport saw: rig's own error types change between
/// its versions, the HTTP status does not.
pub(crate) fn failure(tape: &Tape, key: &str, detail: String) -> Error {
    let kind = match tape.status {
        Some(429) => ErrorKind::RateLimited,
        Some(status) if status >= 500 => ErrorKind::Server,
        Some(status) if status >= 400 => ErrorKind::Refused,
        // A reply that started well: the connection broke, or what arrived could not be read.
        Some(_) if tape.error.is_some() => ErrorKind::Network,
        Some(_) => ErrorKind::Protocol,
        // rig would not build the request (an option the model does not take): nothing went out.
        None if tape.method.is_empty() => ErrorKind::Refused,
        None if tape.unreached => ErrorKind::Unreachable,
        None => ErrorKind::Network,
    };
    // A provider's error text can repeat what it was sent.
    let mut detail = archive::without(key, &detail);
    let refusal = tape
        .status
        .filter(|status| *status >= 400)
        .and_then(|status| StatusCode::from_u16(status).ok());
    let (wait, mut message) = match refusal {
        Some(status) => {
            let body = tape.response_bytes();
            let body = String::from_utf8_lossy(&body);
            let (wait, message) = said::response(key, status, tape.response_headers(), &body);
            (wait, Some(message))
        }
        None => (None, said::quoted(&detail)),
    };
    detail = detail.chars().take(400).collect();
    if key.is_empty() && tape.status == Some(401) {
        for text in [Some(&mut detail), message.as_mut()].into_iter().flatten() {
            text.insert_str(
                0,
                "the server wants a key, and the model's configuration names none \
                 (`api_key_env`): ",
            );
        }
    }
    Error {
        kind,
        detail: detail.into(),
        status: tape.status,
        wait,
        message: message.map(Into::into),
    }
}

/// What did not come within `limit`, as the words of the key `what` say.
pub(crate) fn timeout(what: &str, limit: Duration) -> Error {
    let ms = limit.as_millis() as u64;
    Error::new(ErrorKind::Timeout, say!(what, ms = ms))
}

/// The times by which a reply's pieces must have come ([`crate::Limits`]).
pub(crate) struct Clock {
    limits: Limits,
    first_by: Instant,
    whole: Instant,
}

impl Clock {
    pub fn start(limits: Limits) -> Self {
        let began = Instant::now();
        Self {
            limits,
            first_by: began + Duration::from_millis(limits.first_ms),
            whole: began + Duration::from_millis(limits.total_ms),
        }
    }

    /// The next piece of a reply, the `first` or a later one, or that it did not come in time.
    pub async fn next<S: Stream + Unpin>(
        &self,
        reply: &mut S,
        first: bool,
    ) -> Result<Option<S::Item>, Error> {
        let (what, limit, piece) = if first {
            let limit = Duration::from_millis(self.limits.first_ms);
            ("late.nothing", limit, self.first_by)
        } else {
            let idle = Duration::from_millis(self.limits.idle_ms);
            ("late.nothing_more", idle, Instant::now() + idle)
        };
        let next = tokio::time::timeout_at(piece.min(self.whole), reply.next()).await;
        next.map_err(|_| {
            if piece <= self.whole {
                timeout(what, limit)
            } else {
                timeout("late.no_end", Duration::from_millis(self.limits.total_ms))
            }
        })
    }
}

/// OpenRouter's own figure for the call, from the stream's last `usage` object: at the top of the
/// event in Chat Completions and Anthropic streams, inside `response` in a Responses stream.
fn reported_cost(tape: &Tape) -> Option<f64> {
    let bytes = tape.response_bytes();
    let text = String::from_utf8_lossy(&bytes);
    text.lines()
        .rev()
        .filter_map(|line| line.strip_prefix("data:"))
        .filter_map(|data| serde_json::from_str::<serde_json::Value>(data.trim()).ok())
        .find_map(|event| {
            let usage = event
                .get("usage")
                .or_else(|| event.get("response")?.get("usage"))?;
            usage.get("cost")?.as_f64()
        })
}

pub(crate) fn priced(prices: Prices, input: u64, cached: u64, output: u64) -> f64 {
    let fresh = input.saturating_sub(cached);
    (fresh as f64 * prices.input
        + cached as f64 * prices.cached_input
        + output as f64 * prices.output)
        / 1e6
}

/// Writes the call's archive when the reply is over, however it ended: read to its end, failed,
/// or dropped part of the way.
pub(crate) struct ArchiveAtEnd {
    pub shared: Arc<Shared>,
    /// What the request was sent with, to hide wherever it shows.
    pub key: String,
    pub tape: Arc<Mutex<Tape>>,
    pub sent: std::time::Instant,
    pub number: u64,
}

impl Drop for ArchiveAtEnd {
    fn drop(&mut self) {
        let Some(archive) = self.shared.archive.clone() else {
            return;
        };
        // A reply dropped while the runtime shuts down has nowhere to write from.
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let (tape, sent, number) = (self.tape.clone(), self.sent, self.number);
        let name = self.shared.config.name.clone();
        let key = self.key.clone();
        runtime.spawn_blocking(move || {
            // The transport notes a dropped body when rig lets go of it, just after this guard.
            std::thread::sleep(Duration::from_millis(5));
            let mut document = archive::document(&name, sent, &locked(&tape), archive.keep_images);
            archive::hide(&key, &mut document);
            archive.keep(&format!("{number:06}-{name}.json"), document);
        });
    }
}

impl Model for RigModel {
    fn name(&self) -> &str {
        &self.shared.config.name
    }

    fn id(&self) -> &str {
        &self.shared.config.model
    }

    fn called(&self) -> &str {
        self.shared.config.called()
    }

    fn by_plan(&self) -> bool {
        self.shared.config.provider == Provider::Chatgpt
    }

    fn observation(&self) -> Option<Observation> {
        self.shared.config.observation
    }

    fn points(&self) -> Option<PointsConfig> {
        self.shared.config.points
    }

    fn effort(&self) -> Option<Effort> {
        self.shared.config.effort
    }

    fn instruction(&self) -> Option<&str> {
        self.shared.config.instruction.as_deref()
    }

    fn prices(&self) -> Option<Prices> {
        self.shared.config.prices
    }

    fn live(&self, setup: crate::LiveSetup) -> Result<crate::LiveSession, Error> {
        let config = &self.shared.config;
        match &self.live {
            Some(live) => crate::live::open(live.shared(), setup),
            None if config.provider == Provider::OpenaiLive => {
                crate::openai_live::open(config, &self.shared.key(), setup)
            }
            None => Err(refused(format!(
                "the model `{}` has no live sessions: its provider has none",
                config.name
            ))),
        }
    }

    fn warm(&self) {
        if self.realtime.is_some() || self.shared.config.provider.is_live() {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        // HEAD on the base address: whatever the answer (an API's base often has none), the
        // connection and its TLS session stay in the client's pool for the first request.
        let head = self.shared.raw.head(&self.shared.config.base_url);
        runtime.spawn(async move {
            let _ = head.send().await;
        });
    }

    fn stream(&self, request: Request) -> Reply {
        let reply = self.send(request, false);
        match self.forms.clone() {
            Some(forms) => forms.over(reply),
            None => reply,
        }
    }

    fn point(&self, request: Request) -> Reply {
        self.send(request, true)
    }

    fn ask(&self, questions: Questions) -> Answering {
        match Form::of(self.shared.config.provider) {
            Some(form) => decisions::ask(self.shared.clone(), form, questions),
            None => ask::in_words(self.stream(questions.words), questions.questions.len()),
        }
    }
}

impl RigModel {
    /// Sends the request; one that is `pointing` carries what the configuration adds to such a
    /// question.
    fn send(&self, mut request: Request, pointing: bool) -> Reply {
        if self.shared.config.provider.decides() {
            let error = refused(format!(
                "the model `{}` is a decision model: it answers typed questions, as the judge, \
                 and writes no text",
                self.shared.config.name
            ));
            return Box::pin(futures_util::stream::once(async { Err(error) }));
        }
        // Whoever asks: a judge's or a checker's question comes with a picture too.
        if self.shared.config.observation == Some(Observation::A11yTree) {
            for turn in &mut request.turns {
                turn.parts.retain(|part| !matches!(part, Part::Jpeg(_)));
            }
        }
        if let Some(realtime) = &self.realtime {
            return realtime.stream(request);
        }
        if let Some(live) = &self.live {
            return live.stream(request);
        }
        if self.shared.config.provider == Provider::OpenaiLive {
            let name = &self.shared.config.name;
            let why = format!("the model `{name}` is only talked with: it answers no request");
            return Box::pin(futures_util::stream::iter([Err(refused(why))]));
        }
        let shared = self.shared.clone();
        Box::pin(async_stream::stream! {
            let clock = Clock::start(shared.config.limits);
            let more = shared.config.ask_extra.as_ref().filter(|_| pointing);
            let rig_request = match shared.request(&request, more) {
                Ok(rig_request) => rig_request,
                Err(error) => {
                    yield Err(error);
                    return;
                }
            };
            // A refresh, when the token has expired, comes out of the time for the first piece:
            // the caller waits for one reply, however many requests it takes.
            let (key, account) = match &shared.credential {
                Credential::Key(key) => (key.clone(), None),
                Credential::ChatGpt(chatgpt) => {
                    let by = clock.first_by.min(clock.whole);
                    match tokio::time::timeout_at(by, chatgpt.credential()).await {
                        Ok(Ok(credential)) => credential,
                        Ok(Err(error)) => {
                            yield Err(error);
                            return;
                        }
                        Err(_) => {
                            let limit = Duration::from_millis(clock.limits.first_ms);
                            yield Err(timeout("late.sign_in", limit));
                            return;
                        }
                    }
                }
            };
            let known = shared.marks.get().copied();
            let mut marks = known.unwrap_or_else(|| shared.marks());
            let mut again = false;
            // Once around, but for a service that does not take the marks: until it has answered
            // a request, one it refuses goes again at once with less, within the same limits.
            let (tape, _archive, mut stream, mut begun) = loop {
                let recording =
                    Recording::counting(shared.http.clone(), shared.connections.clone());
                let tape = recording.tape();
                let model = shared.model(recording, &key, account.as_deref(), marks);
                let at = Instant::now();
                let archive = ArchiveAtEnd {
                    shared: shared.clone(),
                    key: key.clone(),
                    tape: tape.clone(),
                    sent: at.into_std(),
                    number: shared.calls.fetch_add(1, Ordering::Relaxed),
                };
                if !again {
                    yield Ok(Event::Sent { at });
                }
                let mut stream = match model.stream(rig_request.clone()) {
                    Ok(stream) => stream,
                    Err(error) => {
                        yield Err(failure(&locked(&tape), &key, error.to_string()));
                        return;
                    }
                };
                let begun = clock.next(&mut stream, true).await;
                let refused = known.is_none() && locked(&tape).status == Some(400);
                if let (true, Some(less)) = (refused, marks.refused()) {
                    (marks, again) = (less, true);
                    continue;
                }
                if matches!(begun, Ok(Some(Ok(_)))) {
                    let _ = shared.marks.set(marks);
                }
                break (tape, archive, stream, Some(begun));
            };
            let mut reading = shared.computer_use.as_ref().map(|_| Reading::default());
            let mut first = true;
            loop {
                let item = match begun.take() {
                    Some(begun) => begun,
                    None => clock.next(&mut stream, false).await,
                };
                let item = match item {
                    Ok(item) => item,
                    Err(late) => {
                        yield Err(late);
                        return;
                    }
                };
                let Some(item) = item else { break };
                let item = match item {
                    Ok(item) => item,
                    Err(error) => {
                        yield Err(failure(&locked(&tape), &key, error.to_string()));
                        return;
                    }
                };
                if first {
                    first = false;
                    // The transport's time for the first body bytes; rig's first item comes a
                    // moment later.
                    let at = locked(&tape)
                        .chunks
                        .first()
                        .map_or_else(Instant::now, |(when, _)| Instant::from_std(*when));
                    yield Ok(Event::FirstByte { at });
                }
                match (item, reading.as_mut()) {
                    (Item::Event(StreamEvent::Text { text, .. }), None) => {
                        yield Ok(Event::Text { delta: text, at: Instant::now() });
                    }
                    // The computer-use model's text is its own; its calls are the commands.
                    (Item::Event(StreamEvent::End { content, .. }), Some(reading)) => {
                        if let Some(lines) = reading.part(&content) {
                            yield Ok(Event::Text { delta: lines, at: Instant::now() });
                        }
                    }
                    _ => {}
                }
            }
            let response = match stream.finish().await {
                Ok(response) => response,
                Err(error) => {
                    yield Err(failure(&locked(&tape), &key, error.to_string()));
                    return;
                }
            };
            let stop = match response.finish_reason() {
                Some(FinishReason::Length) => Stop::Length,
                Some(FinishReason::ContentFilter) => Stop::Filtered,
                // A reason of the provider's own (Gemini's RECITATION, SAFETY and the like): the
                // text stopped where the provider chose, not where the model would have.
                Some(FinishReason::Other(_)) => Stop::Filtered,
                _ => Stop::Complete,
            };
            if let (Some(computer_use), Some(mut reading)) = (&shared.computer_use, reading) {
                if let Some(done) = reading.finish(stop) {
                    yield Ok(Event::Text { delta: done, at: Instant::now() });
                }
                computer_use.remember(reading, response.message());
            }
            let usage = response.usage.input_tokens.zip(response.usage.output_tokens).map(
                |(input_tokens, output_tokens)| {
                    let cached_input_tokens = response.usage.cached_input_tokens.unwrap_or(0);
                    let cost_usd = reported_cost(&locked(&tape)).or_else(|| {
                        shared.config.prices.map(|prices| {
                            priced(prices, input_tokens, cached_input_tokens, output_tokens)
                        })
                    });
                    Usage { input_tokens, cached_input_tokens, output_tokens, cost_usd }
                },
            );
            yield Ok(Event::End { at: Instant::now(), stop, usage });
        })
    }
}
