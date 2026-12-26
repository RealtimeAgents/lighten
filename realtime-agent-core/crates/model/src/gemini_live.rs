//! [`Model`](crate::Model) on a Gemini Live session: one WebSocket kept open across requests.
//!
//! Live answers only in audio, so the model acts through one tool, `computer`, whose
//! `commands` argument is lines of the command language its instructions give; a reply is that
//! call's lines, streamed as text. rig-core holds the socket and the protocol: the handshake,
//! the setup, history, tool calls, resumption handles, errors and closes. This file adds the
//! messages rig has no request for: a content turn that carries a screenshot, and a tool
//! response that asks for no reply.
//!
//! The order of messages matters where a session is asked turn by turn, as here: a screenshot sent on the
//! realtime video channel is not seen (in one that is talked with it is, `live.rs`), while the same JPEG in a
//! content turn is read; an image sent before the tool response is not seen, and a plain tool response makes
//! the model answer from the old screenshot first. So a request on an open session first answers the pending
//! call with `scheduling: SILENT`, then sends its text and screenshot as a content turn. Each screenshot has
//! an id the call must copy back, so a call made from an older screenshot runs nothing. Cancelled and
//! interrupted calls are answered never, as the server wants it.

use std::ops::ControlFlow;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use futures_util::FutureExt;
use ra_words::say;
use rig_core::ProviderError;
use rig_core::completion::ToolDefinition;
use rig_core::link::socket::Sockets;
use rig_core::live::{
    HistoryItem, LiveError, LiveEvent, LiveLane, LiveMachine, LiveSetup, LiveSocket, MIC_STALE,
    RawFrame, ReplyStatus,
};
use rig_core::providers::gemini::GeminiConfig;
use rig_core::providers::gemini::live::{ContextWindowCompression, GeminiLive, GeminiLiveEvent};
use rig_core::session::{Input, LinkSession, Machine, Tx};
use rig_tungstenite::TungsteniteClient;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Mutex;
use tokio::time::Instant;

use crate::archive;
use crate::client::priced;
use crate::config::{ModelConfig, Prices};
use crate::record::unreached;
use crate::said;
use crate::{Error, ErrorKind, Event, Part, Reply, Request, Role, Stop, Usage};

/// The one tool.
const TOOL: &str = "computer";
/// What the instructions add, to say how to answer.
const HOW_TO_ANSWER: &str = "Answer only by calling the `computer` tool: your command lines go \
                             in `commands`, and the id that came with the newest screenshot in \
                             `screenshot`. Do not speak: speaking delays the actions.";
/// The response to a call whose results come with the next content turn.
const ANSWERED: &str = "The results and a new screenshot follow.";
/// The response to a call that came after its reply was over.
const LATE: &str = "Nothing ran: this call came after your reply was read.";
/// The `type` [`Screens`] gives the cancellations it passes on.
pub(crate) const CANCELLATION: &str = "toolCallCancellation";
/// And the one it gives a message that reports usage.
pub(crate) const USAGE: &str = "usageMetadata";

/// A model whose requests go to one Gemini Live session, opened on the first request.
pub(crate) struct LiveModel {
    shared: Arc<Shared>,
}

pub(crate) struct Shared {
    pub(crate) config: ModelConfig,
    pub(crate) key: String,
    /// The configuration's `extra` without `contextWindowCompression`, which rig takes only as
    /// its own option.
    pub(crate) extra: Option<Value>,
    pub(crate) compression: Option<ContextWindowCompression>,
    /// Held for the whole of a reply: one reply at a time uses the session.
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    /// The session between replies. A reply that does not end leaves none.
    open: Option<Open>,
    /// The newest resumption handle of the conversation, and the instructions its session was
    /// set up with.
    handle: Option<(String, String)>,
    /// The id of the newest screenshot sent.
    screenshot: u64,
}

struct Open {
    session: LinkSession<Screens>,
    clock: std::time::Instant,
    system: String,
    /// Calls that wait for their response, and what it says.
    calls: Vec<(String, &'static str)>,
    /// What the provider reported since the last reply ended.
    usage: Option<Usage>,
}

/// rig's Gemini Live machine, with the frames rig has no request for, and the two things it
/// reads but does not pass on: usage and cancelled calls.
pub(crate) struct Screens {
    pub(crate) live: GeminiLive,
}

/// A whole frame, sent as it is.
pub(crate) enum Up {
    /// In order with the other frames, and never dropped.
    Frame(String),
    /// Microphone audio: dropped when the link has not taken it within rig's [`MIC_STALE`],
    /// so that a stalled link does not play the user's words to the model seconds late.
    Mic(String),
    /// What ends the microphone's audio: after all of it, and never dropped.
    MicEnd(String),
}

impl Machine for Screens {
    type Link = LiveSocket;
    type Command = Up;
    type Event = LiveEvent<GeminiLiveEvent>;

    fn step(
        &mut self,
        now: Duration,
        input: Input<Up, LiveSocket>,
        out: &mut Tx<LiveSocket, LiveEvent<GeminiLiveEvent>>,
    ) -> rig_core::session::Turn {
        let mut reports_usage = None;
        let input = match input {
            Input::Command(Up::Frame(frame)) => {
                out.send(LiveLane::Control, frame)?;
                return Ok(ControlFlow::Continue(()));
            }
            Input::Command(Up::Mic(frame)) => {
                out.send_until(LiveLane::Audio, frame, now.saturating_add(MIC_STALE))?;
                return Ok(ControlFlow::Continue(()));
            }
            Input::Command(Up::MicEnd(frame)) => {
                out.send(LiveLane::Audio, frame)?;
                return Ok(ControlFlow::Continue(()));
            }
            Input::Frame(lane, frame) => {
                // `usageMetadata` rides beside a message's other fields.
                if frame.contains("\"usageMetadata\"") {
                    reports_usage = Some(frame.clone());
                }
                if frame.contains(CANCELLATION) {
                    out.emit(LiveEvent::Raw(RawFrame {
                        kind: CANCELLATION.into(),
                        body: frame.clone(),
                    }))?;
                }
                Input::Frame(lane, frame)
            }
            Input::Opened(meta) => Input::Opened(meta),
            Input::Datagram(frame) => Input::Datagram(frame),
            Input::Lane(lane, event) => Input::Lane(lane, event),
            Input::Closed(close) => Input::Closed(close),
            Input::Failed(error) => Input::Failed(error),
            Input::Tick => Input::Tick,
        };
        let turn = self.live.step(now, input, out)?;
        // After what the frame did: a turn's usage comes with its end, and is told after it.
        // The message itself is passed on ([`reported`] reads it): rig's usage has no place for
        // the tokens that are pictures.
        if let Some(body) = reports_usage {
            out.emit(LiveEvent::Raw(RawFrame {
                kind: USAGE.into(),
                body,
            }))?;
        }
        Ok(turn)
    }

    fn deadline(&self) -> Option<Duration> {
        self.live.deadline()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reported {
    usage_metadata: Option<UsageMetadata>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UsageMetadata {
    #[serde(default)]
    prompt_token_count: u64,
    #[serde(default)]
    cached_content_token_count: u64,
    #[serde(default)]
    response_token_count: u64,
    #[serde(default)]
    thoughts_token_count: u64,
    /// How many of the prompt's tokens are of which kind. `gemini-live-1` names every one;
    /// `gemini-4-live` counts some 2,500 more than it names.
    #[serde(default)]
    prompt_tokens_details: Vec<Kind>,
    /// And of the response's; thinking is counted beside them and named no kind.
    #[serde(default)]
    response_tokens_details: Vec<Kind>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Kind {
    /// `TEXT`, `AUDIO` or `IMAGE` in what the real API sent: a frame on the video channel is
    /// counted as `IMAGE`.
    modality: String,
    #[serde(default)]
    token_count: u64,
}

/// The usage a message of the provider's reports ([`USAGE`]), at the model's prices: a turn's,
/// with the whole context of that moment as its input. `None` for a message without one.
///
/// With prices by kind ([`crate::KindPrices`]) each token costs its kind's price, and the
/// tokens no kind is named for, thinking among them, the prices without a kind; nothing is
/// taken off for cached tokens, which the API has not reported so far. Without prices by
/// kind every token costs `input`, `cached_input` or `output`.
pub(crate) fn reported(frame: &str, prices: Option<Prices>) -> Option<Usage> {
    let Reported {
        usage_metadata: Some(usage),
    } = serde_json::from_str(frame).ok()?
    else {
        return None;
    };
    let input = usage.prompt_token_count;
    let cached = usage.cached_content_token_count;
    // Thinking is billed as output and counted beside the response (the real API's totals are
    // prompt + response + thoughts).
    let output = usage.response_token_count + usage.thoughts_token_count;
    let cost = |prices: Prices| {
        let Some(kinds) = prices.kinds else {
            return priced(prices, input, cached, output);
        };
        // The tokens of `named` at their kinds' prices, and the rest of `count` at `other`.
        let by_kind = |named: &[Kind], count: u64, price: &dyn Fn(&str) -> Option<f64>, other| {
            let mut dollars = 0.0;
            let mut left = count;
            for kind in named {
                if let Some(price) = price(&kind.modality) {
                    dollars += kind.token_count as f64 * price;
                    left = left.saturating_sub(kind.token_count);
                }
            }
            dollars + left as f64 * other
        };
        let into = by_kind(
            &usage.prompt_tokens_details,
            input,
            &|kind| match kind {
                "TEXT" => Some(kinds.input_text),
                "IMAGE" => Some(kinds.input_image),
                "AUDIO" => Some(kinds.input_audio),
                _ => None,
            },
            prices.input,
        );
        let out = by_kind(
            &usage.response_tokens_details,
            output,
            &|kind| match kind {
                "TEXT" => Some(kinds.output_text),
                "AUDIO" => Some(kinds.output_audio),
                _ => None,
            },
            prices.output,
        );
        (into + out) / 1e6
    };
    Some(Usage {
        input_tokens: input,
        cached_input_tokens: cached,
        output_tokens: output,
        cost_usd: prices.map(cost),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Cancelled {
    pub(crate) tool_call_cancellation: Ids,
}

#[derive(Deserialize)]
pub(crate) struct Ids {
    pub(crate) ids: Vec<String>,
}

#[derive(Deserialize)]
struct Computer {
    commands: String,
    #[serde(default)]
    screenshot: Option<String>,
}

impl LiveModel {
    /// Takes `contextWindowCompression` out of the configuration's `extra`; the rest is merged
    /// into each session's setup.
    pub(crate) fn new(config: ModelConfig, key: String) -> Result<Self, Error> {
        let mut extra = config.extra.clone();
        let compression = match extra
            .as_mut()
            .and_then(Value::as_object_mut)
            .and_then(|fields| fields.remove("contextWindowCompression"))
        {
            None => None,
            Some(value) => Some(compression(&value).ok_or_else(|| {
                refused(format!(
                    "`contextWindowCompression` needs `triggerTokens` and \
                     `slidingWindow.targetTokens` as numbers, not {value}"
                ))
            })?),
        };
        Ok(Self {
            shared: Arc::new(Shared {
                config,
                key,
                extra,
                compression,
                state: Arc::default(),
            }),
        })
    }

    pub(crate) fn stream(&self, request: Request) -> Reply {
        let shared = self.shared.clone();
        Box::pin(async_stream::stream! {
            let Some(last) = request.turns.last() else {
                yield Err(refused("a request needs at least one turn".into()));
                return;
            };
            let mut state = shared.state.clone().lock_owned().await;
            let sent = Instant::now();
            yield Ok(Event::Sent { at: sent });

            // A request that carries earlier turns goes on with the conversation; one without
            // them begins a new one, and so does a change of instructions.
            let continuing = request.turns.len() > 1;
            let mut open = state
                .open
                .take()
                .filter(|open| continuing && open.system == request.system);
            if let Some(session) = open.as_mut()
                && !catch_up(session, &mut state.handle, &shared.config)
            {
                open = None;
            }
            let mut frames = Vec::new();
            let (mut open, ready) = match open {
                Some(mut open) => {
                    if !open.calls.is_empty() {
                        let calls = open.calls.iter().map(|(call, output)| (call.as_str(), *output));
                        frames.push(answer(calls, true));
                        open.calls.clear();
                    }
                    (open, true)
                }
                None => {
                    let resume = state
                        .handle
                        .as_ref()
                        .filter(|(system, _)| continuing && *system == request.system)
                        .map(|(_, handle)| handle.clone());
                    if resume.is_none() {
                        state.handle = None;
                    }
                    match shared.connect(&request, resume) {
                        Ok(open) => (open, false),
                        Err(error) => {
                            yield Err(error);
                            return;
                        }
                    }
                }
            };
            state.screenshot += 1;
            let screenshot = state.screenshot.to_string();
            frames.push(content_turn(&last.parts, &screenshot));
            // An open session takes the frames now, a new one once it is set up.
            let mut waiting = None;
            if ready {
                if let Err(error) = send(&mut open, frames, &shared.key) {
                    yield Err(error);
                    return;
                }
            } else {
                waiting = Some(frames);
            }

            let limits = shared.config.limits;
            let whole = sent + Duration::from_millis(limits.total_ms);
            let mut first: Option<Instant> = None;
            let mut last_piece = sent;
            let mut spoke = false;
            loop {
                let (what, limit) = match first {
                    None => ("late.nothing", limits.first_ms),
                    Some(_) => ("late.nothing_more", limits.idle_ms),
                };
                let limit = Duration::from_millis(limit);
                let piece = last_piece + limit;
                let turn = open.session.turn(&open.clock);
                let step = match tokio::time::timeout_at(piece.min(whole), turn).await {
                    Ok(step) => step,
                    Err(_) if piece <= whole => {
                        yield Err(timeout(what, limit));
                        return;
                    }
                    Err(_) => {
                        let total = Duration::from_millis(limits.total_ms);
                        yield Err(timeout("late.no_end", total));
                        return;
                    }
                };
                let mut lines = Vec::new();
                let mut called = false;
                let mut ended = false;
                let mut failed = None;
                let mut arrived = None;
                let mut refusals = Vec::new();
                while let Some(event) = open.session.event() {
                    match event {
                        LiveEvent::Ready { .. } => {
                            if let Some(frames) = waiting.take()
                                && let Err(error) = send(&mut open, frames, &shared.key)
                            {
                                failed = Some(error);
                            }
                        }
                        LiveEvent::Native(GeminiLiveEvent::Resumable { handle }) => {
                            state.handle = Some((open.system.clone(), handle));
                        }
                        LiveEvent::Raw(raw) if raw.kind == USAGE => {
                            add(&mut open.usage, &raw.body, &shared.config);
                        }
                        LiveEvent::Raw(raw) if raw.kind == CANCELLATION => cancel(&mut open, &raw),
                        LiveEvent::Audio(_) | LiveEvent::Said { .. } => {
                            spoke = true;
                            arrived.get_or_insert_with(Instant::now);
                        }
                        LiveEvent::ToolCall { call, name, arguments, .. } => {
                            arrived.get_or_insert_with(Instant::now);
                            match serde_json::from_str::<Computer>(&arguments) {
                                Ok(computer) if name == TOOL => {
                                    if computer.screenshot.as_deref() == Some(screenshot.as_str()) {
                                        called = true;
                                        open.calls.push((call, ANSWERED));
                                        lines.extend(
                                            computer
                                                .commands
                                                .lines()
                                                .filter(|line| !line.trim().is_empty())
                                                .map(|line| format!("{line}\n")),
                                        );
                                    } else {
                                        refusals.push(call);
                                    }
                                }
                                _ => {
                                    failed = Some(Error::new(
                                        ErrorKind::Protocol,
                                        format!("the model called `{name}` with {arguments:.200}"),
                                    ));
                                }
                            }
                        }
                        // The turn ended after the model spoke and called nothing: a reply
                        // without commands. An end before it spoke closes the turn whose call
                        // this request answered. An interrupted turn ends as cut, and its
                        // replacement is still to come.
                        LiveEvent::ReplyEnded { status: ReplyStatus::Completed, .. } if spoke => {
                            ended = true;
                        }
                        LiveEvent::Error(error) => failed = Some(live_error(&error, &shared.key)),
                        _ => {}
                    }
                }
                if let Some(at) = arrived {
                    if first.is_none() {
                        first = Some(at);
                        yield Ok(Event::FirstByte { at });
                    }
                    last_piece = at;
                }
                if failed.is_none() && !called && !refusals.is_empty() {
                    // A call made from another screenshot runs nothing; the model is told, and
                    // answers again within this reply.
                    let output = format!(
                        "Nothing ran: `screenshot` must be the newest screenshot's id, {screenshot}."
                    );
                    let calls = refusals.iter().map(|call| (call.as_str(), output.as_str()));
                    failed = send(&mut open, vec![answer(calls, false)], &shared.key).err();
                }
                if let Some(error) = failed {
                    yield Err(error);
                    return;
                }
                match step {
                    Ok(ControlFlow::Continue(())) => {}
                    Ok(ControlFlow::Break(())) => {
                        yield Err(closed());
                        return;
                    }
                    Err(error) => {
                        yield Err(broken(&error, &shared.key));
                        return;
                    }
                }
                if called || ended {
                    for delta in lines {
                        yield Ok(Event::Text { delta, at: Instant::now() });
                    }
                    let usage = open.usage.take();
                    state.open = Some(open);
                    yield Ok(Event::End { at: Instant::now(), stop: Stop::Complete, usage });
                    return;
                }
            }
        })
    }
}

impl Shared {
    /// A session not yet dialled: the first turn of its reply opens it. Resumed with `resume`,
    /// or else started with the request's earlier turns as its history.
    fn connect(&self, request: &Request, resume: Option<String>) -> Result<Open, Error> {
        let earlier = &request.turns[..request.turns.len() - 1];
        let history = match resume {
            Some(_) => Vec::new(),
            None => earlier
                .iter()
                .map(|turn| {
                    let text = turn
                        .parts
                        .iter()
                        .filter_map(|part| match part {
                            Part::Text(text) => Some(text.as_str()),
                            Part::Jpeg(_) => None,
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    match turn.role {
                        Role::User => HistoryItem::Person(text),
                        Role::Assistant => HistoryItem::Assistant(text),
                    }
                })
                .collect(),
        };
        let tool = ToolDefinition::new(
            TOOL.try_into().expect("the tool's name is not empty"),
            "Runs commands on the computer, one command a line, in the command language of \
             your instructions. The results and a new screenshot come in the next message.",
            json!({
                "type": "OBJECT",
                "properties": {
                    "commands": {
                        "type": "STRING",
                        "description": "Command lines, one command a line."
                    },
                    "screenshot": {
                        "type": "STRING",
                        "description": "The id of the newest screenshot, from the text that \
                                        came with it. Never from what the screen shows."
                    }
                },
                "required": ["commands", "screenshot"]
            }),
        );
        let setup = LiveSetup {
            model: self.config.model.clone(),
            instructions: format!("{}\n\n{HOW_TO_ANSWER}", request.system),
            tools: vec![tool],
            history,
            extra: self.extra.clone(),
            ..LiveSetup::default()
        };
        let mut live = GeminiLive::new(setup).with_resumption(true);
        if let Some(compression) = self.compression {
            live = live.with_context_compression(compression);
        }
        if let Some(handle) = resume {
            live = live.with_resume(handle);
        }
        live.validate_setup()
            .map_err(|error| refused(format!("the Live setup: {error}")))?;
        let dial = GeminiConfig::new(self.key.as_str())
            .with_base_url(&self.config.base_url)
            .live_socket()
            .map_err(|error| refused(format!("the Live address: {error}")))?;
        Ok(Open {
            session: LinkSession::open(
                Screens { live },
                &Sockets::new(TungsteniteClient::new()),
                dial,
            ),
            clock: std::time::Instant::now(),
            system: request.system.clone(),
            calls: Vec::new(),
            usage: None,
        })
    }
}

/// Reads what arrived since the last reply: resumption handles, usage, cancellations, a late
/// call, a close. False when the session is over.
fn catch_up(open: &mut Open, handle: &mut Option<(String, String)>, config: &ModelConfig) -> bool {
    loop {
        let Some(step) = open.session.turn(&open.clock).now_or_never() else {
            return true;
        };
        while let Some(event) = open.session.event() {
            match event {
                LiveEvent::Native(GeminiLiveEvent::Resumable { handle: value }) => {
                    *handle = Some((open.system.clone(), value));
                }
                LiveEvent::Raw(raw) if raw.kind == USAGE => add(&mut open.usage, &raw.body, config),
                LiveEvent::Raw(raw) if raw.kind == CANCELLATION => cancel(open, &raw),
                // Gemini stopped its turn: the calls it made there take no response.
                LiveEvent::PersonStarted { .. } => open.calls.clear(),
                LiveEvent::ToolCall { call, .. } => open.calls.push((call, LATE)),
                _ => {}
            }
        }
        if !matches!(step, Ok(ControlFlow::Continue(()))) {
            return false;
        }
    }
}

/// Calls the provider took back wait for no response.
fn cancel(open: &mut Open, raw: &RawFrame) {
    if let Ok(Cancelled {
        tool_call_cancellation: Ids { ids },
    }) = serde_json::from_str(&raw.body)
    {
        open.calls.retain(|(call, _)| !ids.contains(call));
    }
}

fn send(open: &mut Open, frames: Vec<String>, key: &str) -> Result<(), Error> {
    for frame in frames {
        match open.session.command(open.clock.elapsed(), Up::Frame(frame)) {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return Err(closed()),
            Err(error) => return Err(broken(&error, key)),
        }
    }
    Ok(())
}

/// The responses to `calls`. A silent one asks for no reply: the next content turn does. rig's
/// own tool result has no `scheduling`.
fn answer<'a>(calls: impl Iterator<Item = (&'a str, &'a str)>, silent: bool) -> String {
    let responses: Vec<Value> = calls
        .map(|(id, output)| {
            let mut response = json!({"id": id, "name": TOOL, "response": {"output": output}});
            if silent {
                response["scheduling"] = json!("SILENT");
            }
            response
        })
        .collect();
    json!({"toolResponse": {"functionResponses": responses}}).to_string()
}

/// A user turn with its text, its screenshot and the screenshot's id, that asks for a reply.
/// rig sends text only.
fn content_turn(parts: &[Part], screenshot: &str) -> String {
    let mut sent: Vec<Value> = parts
        .iter()
        .map(|part| match part {
            Part::Text(text) => json!({"text": text}),
            Part::Jpeg(bytes) => {
                json!({"inlineData": {"mimeType": "image/jpeg", "data": STANDARD.encode(bytes)}})
            }
        })
        .collect();
    sent.push(json!({"text": format!("Screenshot id: {screenshot}")}));
    json!({"clientContent": {"turns": [{"role": "user", "parts": sent}], "turnComplete": true}})
        .to_string()
}

/// `contextWindowCompression` as Gemini spells it: rig refuses it among the setup's extra
/// fields and takes it as [`ContextWindowCompression`].
fn compression(value: &Value) -> Option<ContextWindowCompression> {
    let trigger = value.get("triggerTokens")?.as_u64()?;
    let target = value.get("slidingWindow")?.get("targetTokens")?.as_u64()?;
    Some(ContextWindowCompression::new(trigger, target))
}

impl LiveModel {
    /// What a streaming session ([`crate::live`]) is opened with.
    pub(crate) fn shared(&self) -> &Shared {
        &self.shared
    }
}

/// Adds the usage `frame` reports to what the reply has used so far.
fn add(total: &mut Option<Usage>, frame: &str, config: &ModelConfig) {
    let Some(turn) = reported(frame, config.prices) else {
        return;
    };
    let sum = total.get_or_insert(Usage {
        input_tokens: 0,
        cached_input_tokens: 0,
        output_tokens: 0,
        cost_usd: None,
    });
    sum.input_tokens += turn.input_tokens;
    sum.cached_input_tokens += turn.cached_input_tokens;
    sum.output_tokens += turn.output_tokens;
    sum.cost_usd = turn.cost_usd.map(|cost| sum.cost_usd.unwrap_or(0.0) + cost);
}

pub(crate) fn refused(detail: String) -> Error {
    Error::new(ErrorKind::Refused, detail)
}

/// What did not come within `limit`, as the words of the key `what` say.
pub(crate) fn timeout(what: &str, limit: Duration) -> Error {
    let ms = limit.as_millis() as u64;
    Error::new(ErrorKind::Timeout, say!(what, ms = ms))
}

pub(crate) fn closed() -> Error {
    Error::new(ErrorKind::Network, say!("model.closed"))
}

fn detail(key: &str, text: &str) -> String {
    archive::without(key, text).chars().take(400).collect()
}

/// The provider's error event or close status. Gemini closes with 1007 or 1008 for a request
/// or key it refuses, and with 1011 for its own failure.
pub(crate) fn live_error(error: &LiveError, key: &str) -> Error {
    let kind = match error {
        LiveError::Closed {
            code: 1007 | 1008, ..
        } => ErrorKind::Refused,
        LiveError::Closed { code: 1011, .. } => ErrorKind::Server,
        LiveError::Closed { .. } => ErrorKind::Network,
        _ => ErrorKind::Refused,
    };
    let message = match error {
        LiveError::Closed { reason: said, .. } | LiveError::Provider { message: said, .. } => {
            Some(archive::without(key, said)).filter(|said| !said.is_empty())
        }
        _ => None,
    };
    Error {
        message: message.map(Into::into),
        ..Error::new(kind, detail(key, &error.to_string()))
    }
}

/// A failed link: a refused handshake by its HTTP status, a server that was not reached, anything
/// else as the network's.
pub(crate) fn broken(error: &ProviderError, key: &str) -> Error {
    let refusal = error.provider_response_status();
    let status = refusal.map(|status| status.as_u16());
    let kind = match status {
        Some(429) => ErrorKind::RateLimited,
        Some(status) if status >= 500 => ErrorKind::Server,
        Some(status) if status >= 400 => ErrorKind::Refused,
        None if unreached(error) => ErrorKind::Unreachable,
        _ => ErrorKind::Network,
    };
    let (wait, message) = refusal
        .map(|status| {
            let headers = error.provider_response_headers().cloned();
            let body = error.provider_response_body().unwrap_or_default();
            said::response(key, status, headers.unwrap_or_default(), body)
        })
        .unzip();
    Error {
        kind,
        detail: detail(key, &error.to_string()).into(),
        status,
        wait: wait.flatten(),
        message: message.map(Into::into),
    }
}
