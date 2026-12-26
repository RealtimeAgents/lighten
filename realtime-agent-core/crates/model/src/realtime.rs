//! [`Model`] on OpenAI's Realtime API: text replies over a WebSocket session that stays open
//! between requests.
//!
//! rig-core gives the session's handshake (`OpenAIConfig::realtime_socket`: the address and the
//! key header) and `rig-tungstenite` the socket. rig's own Realtime machine is a voice machine:
//! it asks for audio out, has no way to send an image, passes text events by only as raw frames
//! and reads no usage. So the frames of a text reply are written and read here.
//!
//! Each request is one out-of-band response (`response.create` with `conversation: "none"`):
//! the request is its whole context, as with the HTTP providers, and the session keeps nothing
//! of it. A session carries one request at a time. A request that finds no free session opens
//! one; a session whose request is over waits in the model for the next. The socket goes straight
//! to the server: no proxy is used.

use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use bytes::Bytes;
use futures_core::Stream;
use futures_util::{FutureExt, SinkExt, StreamExt};
use rig_core::http_client;
use rig_core::providers::openai::OpenAIConfig;
use rig_core::ws_client::{ConnectOptions, Frame, FrameSink, WebSocketClientExt};
use rig_tungstenite::TungsteniteClient;
use serde_json::{Map, Value, json};
use tokio::time::Instant;

use crate::archive::{self, Archive};
use crate::client::{priced, timeout};
use crate::config::{ModelConfig, Prices};
use crate::record::{Tape, pairs, unreached};
use crate::said;
use crate::{Error, ErrorKind, Event, Part, Reply, Request, Role, Stop, Usage};

/// A model reached over OpenAI's Realtime API.
pub(crate) struct Realtime {
    shared: Arc<Shared>,
}

struct Shared {
    config: ModelConfig,
    key: String,
    openai: OpenAIConfig,
    /// Merged into every response's settings.
    extra: Map<String, Value>,
    /// Open sessions no request is using, the most recently used last.
    free: Mutex<Vec<Session>>,
    archive: Option<Archive>,
    calls: AtomicU64,
}

/// One open WebSocket session.
struct Session {
    sink: FrameSink,
    source: Pin<Box<dyn Stream<Item = http_client::Result<Frame>> + Send>>,
}

impl Session {
    /// Whether the server has kept the session open while it was free. What arrived meanwhile
    /// belongs to no request and is read away: the answer to a cancel that came too late.
    fn still_open(&mut self) -> bool {
        loop {
            match self.source.next().now_or_never() {
                None => return true,
                Some(Some(Ok(Frame::Close(_)) | Err(_)) | None) => return false,
                Some(Some(Ok(_))) => {}
            }
        }
    }
}

fn refused(detail: String) -> Error {
    Error::new(ErrorKind::Refused, detail)
}

fn network(detail: String) -> Error {
    Error::new(ErrorKind::Network, detail)
}

/// The next frame's text: `None` for a frame that carries no event, a ping or a pong; an error
/// when the session ended.
fn text_of(next: Option<http_client::Result<Frame>>) -> Result<Option<String>, Error> {
    match next {
        Some(Ok(Frame::Text(text))) => Ok(Some(text)),
        Some(Ok(Frame::Close(Some(close)))) => Err(network(format!(
            "the server closed the session: {} {}",
            close.code, close.reason
        ))),
        Some(Ok(Frame::Close(None))) => Err(network("the server closed the session".into())),
        Some(Ok(_)) => Ok(None),
        Some(Err(error)) => Err(network(error.to_string())),
        None => Err(network("the connection ended".into())),
    }
}

fn parsed(text: &str) -> Result<Value, Error> {
    serde_json::from_str(text).map_err(|error| {
        Error::new(
            ErrorKind::Protocol,
            format!("an event that is not JSON: {error}"),
        )
    })
}

/// Waits for `future` until `piece` or the reply's last moment `whole`, whichever comes first.
async fn within<T>(
    future: impl Future<Output = T>,
    (piece, what, limit): (Instant, &str, Duration),
    (whole, total): (Instant, Duration),
) -> Result<T, Error> {
    match tokio::time::timeout_at(piece.min(whole), future).await {
        Ok(value) => Ok(value),
        Err(_) if piece <= whole => Err(timeout(what, limit)),
        Err(_) => Err(timeout("late.no_end", total)),
    }
}

impl Realtime {
    pub(crate) fn new(
        config: ModelConfig,
        key: String,
        archive: Option<Archive>,
    ) -> Result<Self, Error> {
        let extra = match &config.extra {
            None => Map::new(),
            Some(Value::Object(extra)) => extra.clone(),
            Some(_) => return Err(refused("`extra` must be a JSON object".into())),
        };
        let openai = OpenAIConfig::new(key.as_str()).with_base_url(config.base_url.as_str());
        Ok(Self {
            shared: Arc::new(Shared {
                calls: AtomicU64::new(archive.as_ref().map_or(0, archive::next_number)),
                config,
                key,
                openai,
                extra,
                free: Mutex::default(),
                archive,
            }),
        })
    }

    pub(crate) fn stream(&self, request: Request) -> Reply {
        let shared = self.shared.clone();
        Box::pin(async_stream::stream! {
            let limits = shared.config.limits;
            let (first, idle, total) = (
                Duration::from_millis(limits.first_ms),
                Duration::from_millis(limits.idle_ms),
                Duration::from_millis(limits.total_ms),
            );
            let number = shared.calls.fetch_add(1, Ordering::Relaxed);
            let event_id = format!("ra-{number}");
            let frame = shared.create(&request, &event_id);
            let sent = Instant::now();
            let whole = (sent + total, total);
            let mut lease = Lease {
                shared: shared.clone(),
                number,
                sent: sent.into_std(),
                tape: Tape {
                    method: "WEBSOCKET".into(),
                    request_body: Bytes::from(frame.clone()),
                    ..Tape::default()
                },
                session: shared.take_free(),
                state: State::Free,
            };
            yield Ok(Event::Sent { at: sent });
            if lease.session.is_none() {
                let opened = within(shared.connect(&mut lease.tape), (sent + first, "late.nothing", first), whole).await;
                match opened.and_then(|opened| opened) {
                    Ok(session) => lease.session = Some(session),
                    Err(error) => {
                        lease.failed(&error);
                        yield Err(error);
                        return;
                    }
                }
            }
            let session = lease.session.as_mut().expect("a session was taken or opened above");
            // Set before the send: a send dropped part of the way may still have reached the server.
            lease.state = State::Running { event: event_id.clone(), response: None };
            if let Err(error) = session.sink.send(Frame::Text(frame)).await {
                let error = network(error.to_string());
                lease.state = State::Broken;
                lease.failed(&error);
                yield Err(error);
                return;
            }
            let mut started = false;
            loop {
                let piece = if started {
                    (Instant::now() + idle, "late.nothing_more", idle)
                } else {
                    (sent + first, "late.nothing", first)
                };
                let session = lease.session.as_mut().expect("held until the lease is dropped");
                let next = match within(session.source.next(), piece, whole).await {
                    Ok(next) => next,
                    Err(error) => {
                        lease.failed(&error);
                        yield Err(error);
                        return;
                    }
                };
                let at = Instant::now();
                let text = match text_of(next) {
                    Ok(Some(text)) => text,
                    Ok(None) => continue,
                    Err(error) => {
                        lease.state = State::Broken;
                        lease.failed(&error);
                        yield Err(error);
                        return;
                    }
                };
                lease.tape.chunks.push((at.into_std(), Bytes::from(text.clone())));
                if !started {
                    started = true;
                    yield Ok(Event::FirstByte { at });
                }
                let event = match parsed(&text) {
                    Ok(event) => event,
                    Err(error) => {
                        lease.failed(&error);
                        yield Err(error);
                        return;
                    }
                };
                match event["type"].as_str() {
                    Some("response.created") => {
                        if let State::Running { response, .. } = &mut lease.state {
                            *response = event["response"]["id"].as_str().map(str::to_owned);
                        }
                    }
                    Some("response.output_text.delta") => {
                        if let Some(delta) = event["delta"].as_str() {
                            yield Ok(Event::Text { delta: delta.to_owned(), at });
                        }
                    }
                    Some("response.done") => {
                        lease.state = State::Free;
                        lease.tape.end = Some(at.into_std());
                        match ended(&event["response"], shared.config.prices) {
                            Ok((stop, usage)) => yield Ok(Event::End { at, stop, usage }),
                            Err(error) => {
                                lease.failed(&error);
                                yield Err(error);
                            }
                        }
                        return;
                    }
                    // An error that names another of this side's events is the answer to a cancel
                    // that came after its response ended.
                    Some("error") if event["error"]["event_id"].as_str().is_none_or(|named| named == event_id) => {
                        let error = shared.refusal(&event["error"]);
                        lease.state = State::Free;
                        lease.failed(&error);
                        yield Err(error);
                        return;
                    }
                    _ => {}
                }
            }
        })
    }
}

impl Shared {
    /// A free session the server has not closed, if there is one.
    fn take_free(&self) -> Option<Session> {
        let mut free = self
            .free
            .lock()
            .expect("no code panics while holding the free sessions");
        while let Some(mut session) = free.pop() {
            if session.still_open() {
                return Some(session);
            }
        }
        None
    }

    fn give_back(&self, session: Session) {
        self.free
            .lock()
            .expect("no code panics while holding the free sessions")
            .push(session);
    }

    /// Opens a session and waits for the server's `session.created`.
    async fn connect(&self, tape: &mut Tape) -> Result<Session, Error> {
        let handshake = self
            .openai
            .realtime_socket(&self.config.model)
            .map_err(|error| refused(format!("the session's address: {error}")))?;
        tape.uri = handshake.uri().to_string();
        tape.request_headers = pairs(handshake.headers());
        let socket = TungsteniteClient::new()
            .connect(handshake, ConnectOptions::new())
            .await
            .map_err(|error| self.handshake_failure(&error))?;
        tape.head = Some(std::time::Instant::now());
        tape.status = Some(socket.status.as_u16());
        tape.response_headers = pairs(&socket.headers);
        let mut session = Session {
            sink: socket.sink,
            source: socket.stream,
        };
        loop {
            let Some(text) = text_of(session.source.next().await)? else {
                continue;
            };
            let event = parsed(&text)?;
            match event["type"].as_str() {
                Some("session.created") => return Ok(session),
                Some("error") => return Err(self.refusal(&event["error"])),
                _ => {}
            }
        }
    }

    /// The `response.create` event for `request`.
    fn create(&self, request: &Request, event_id: &str) -> String {
        let input: Vec<Value> = request
            .turns
            .iter()
            .map(|turn| {
                let (role, text) = match turn.role {
                    Role::User => ("user", "input_text"),
                    Role::Assistant => ("assistant", "output_text"),
                };
                let content: Vec<Value> = turn
                    .parts
                    .iter()
                    .filter_map(|part| match part {
                        Part::Text(said) => Some(json!({"type": text, "text": said})),
                        Part::Jpeg(jpeg) if turn.role == Role::User => {
                            let data = base64::engine::general_purpose::STANDARD.encode(jpeg);
                            Some(json!({
                                "type": "input_image",
                                "image_url": format!("data:image/jpeg;base64,{data}"),
                            }))
                        }
                        // The model's own messages hold text only.
                        Part::Jpeg(_) => None,
                    })
                    .collect();
                json!({"type": "message", "role": role, "content": content})
            })
            .collect();
        let mut response = json!({
            "conversation": "none",
            "output_modalities": ["text"],
            "instructions": request.system,
            "max_output_tokens": request.max_output_tokens,
            "input": input,
        });
        response
            .as_object_mut()
            .expect("built as an object above")
            .extend(self.extra.clone());
        json!({"type": "response.create", "event_id": event_id, "response": response}).to_string()
    }

    /// A provider's text can repeat what it was sent.
    fn shown(&self, detail: &str) -> String {
        archive::without(&self.key, detail)
            .chars()
            .take(400)
            .collect()
    }

    fn handshake_failure(&self, error: &http_client::Error) -> Error {
        let refusal = error.non_success_status();
        let status = refusal.map(|status| status.as_u16());
        let kind = match status {
            Some(429) => ErrorKind::RateLimited,
            Some(status) if status >= 500 => ErrorKind::Server,
            Some(_) => ErrorKind::Refused,
            None if unreached(error) => ErrorKind::Unreachable,
            None => ErrorKind::Network,
        };
        let detail = match error.non_success_body() {
            Some(body) => body.to_string(),
            None => error.to_string(),
        };
        let (wait, message) = refusal
            .map(|status| {
                let headers = error.non_success_headers().cloned().unwrap_or_default();
                said::response(&self.key, status, headers, &detail)
            })
            .unzip();
        Error {
            kind,
            detail: self.shown(&detail).into(),
            status,
            wait: wait.flatten(),
            message: message.map(Into::into),
        }
    }

    /// The server's `error` event as an error.
    fn refusal(&self, error: &Value) -> Error {
        let kind = match error["type"].as_str() {
            Some("server_error") => ErrorKind::Server,
            _ => ErrorKind::Refused,
        };
        let detail = format!(
            "{} ({})",
            error["message"].as_str().unwrap_or_default(),
            error["code"].as_str().unwrap_or("no code"),
        );
        Error::new(kind, self.shown(&detail))
    }
}

/// How a response ended, and what it used, from `response.done`'s response.
fn ended(response: &Value, prices: Option<Prices>) -> Result<(Stop, Option<Usage>), Error> {
    let stop = match response["status"].as_str() {
        Some("completed") => Stop::Complete,
        Some("incomplete") => match response["status_details"]["reason"].as_str() {
            Some("max_output_tokens") => Stop::Length,
            // The text stopped where the provider chose: `content_filter` and the like.
            _ => Stop::Filtered,
        },
        _ => {
            let details = response["status_details"].to_string();
            let detail = format!("the response ended as {}: {details}", response["status"]);
            return Err(Error {
                message: said::message(&details).map(Into::into),
                ..Error::new(
                    ErrorKind::Server,
                    detail.chars().take(400).collect::<String>(),
                )
            });
        }
    };
    let usage = &response["usage"];
    let usage = usage["input_tokens"]
        .as_u64()
        .zip(usage["output_tokens"].as_u64())
        .map(|(input_tokens, output_tokens)| {
            // OpenAI's own example of the usage object has no cached count.
            let cached_input_tokens = usage["input_token_details"]["cached_tokens"]
                .as_u64()
                .unwrap_or(0);
            Usage {
                input_tokens,
                cached_input_tokens,
                output_tokens,
                cost_usd: prices
                    .map(|prices| priced(prices, input_tokens, cached_input_tokens, output_tokens)),
            }
        });
    Ok((stop, usage))
}

/// What became of the session a request used, as far as the request knows.
enum State {
    /// Nothing of the request is in flight on it.
    Free,
    /// The response `event` asked for has not ended; `response` is its id once the server named it.
    Running {
        event: String,
        response: Option<String>,
    },
    /// It failed or the server closed it.
    Broken,
}

/// One request's hold on a session, and its record. When the request is over, however it ended,
/// the record is archived and the session given back: at once when free, after cancelling the
/// response when one is still running, and not at all when broken.
struct Lease {
    shared: Arc<Shared>,
    number: u64,
    sent: std::time::Instant,
    tape: Tape,
    session: Option<Session>,
    state: State,
}

impl Lease {
    fn failed(&mut self, error: &Error) {
        self.tape.error = Some((std::time::Instant::now(), error.detail.to_string()));
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let state = std::mem::replace(&mut self.state, State::Broken);
        let running = matches!(state, State::Running { .. });
        if running && self.tape.error.is_none() {
            self.tape.dropped = Some(std::time::Instant::now());
        }
        match (self.session.take(), state) {
            (Some(session), State::Free) => self.shared.give_back(session),
            (Some(session), State::Running { event, response }) => {
                // A reply dropped while the runtime shuts down has nothing to cancel on.
                if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                    let shared = self.shared.clone();
                    let (number, wait) = (
                        self.number,
                        Duration::from_millis(shared.config.limits.idle_ms),
                    );
                    runtime.spawn(async move {
                        if let Some(session) = cancel(session, number, &event, response, wait).await
                        {
                            shared.give_back(session);
                        }
                    });
                }
            }
            _ => {}
        }
        let (Some(archive), Ok(runtime)) = (
            self.shared.archive.clone(),
            tokio::runtime::Handle::try_current(),
        ) else {
            return;
        };
        let tape = std::mem::take(&mut self.tape);
        let (name, key, sent) = (
            self.shared.config.name.clone(),
            self.shared.key.clone(),
            self.sent,
        );
        let file = format!("{:06}-{name}.json", self.number);
        runtime.spawn_blocking(move || {
            let mut document = archive::document(&name, sent, &tape, archive.keep_images);
            archive::hide(&key, &mut document);
            archive.keep(&file, document);
        });
    }
}

fn cancel_frame(number: u64, response: &str) -> Frame {
    Frame::Text(
        json!({"type": "response.cancel", "event_id": format!("ra-{number}-cancel"), "response_id": response})
            .to_string(),
    )
}

/// Cancels the response `event` asked for and reads the session up to that response's end, so
/// that nothing of it reaches the next request. The session comes back unless it broke or the
/// end did not come within `wait`.
async fn cancel(
    mut session: Session,
    number: u64,
    event: &str,
    mut response: Option<String>,
    wait: Duration,
) -> Option<Session> {
    let until = Instant::now() + wait;
    if let Some(id) = &response {
        session.sink.send(cancel_frame(number, id)).await.ok()?;
    }
    loop {
        let next = tokio::time::timeout_at(until, session.source.next())
            .await
            .ok()??
            .ok()?;
        let Frame::Text(text) = next else {
            continue;
        };
        let answer: Value = serde_json::from_str(&text).ok()?;
        match answer["type"].as_str() {
            Some("response.created") if response.is_none() => {
                let id = answer["response"]["id"].as_str()?.to_owned();
                session.sink.send(cancel_frame(number, &id)).await.ok()?;
                response = Some(id);
            }
            Some("response.done") => return Some(session),
            // The request was refused: no response is coming.
            Some("error") if answer["error"]["event_id"].as_str() == Some(event) => {
                return Some(session);
            }
            _ => {}
        }
    }
}
