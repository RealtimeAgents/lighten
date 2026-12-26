//! A session that streams both ways: what goes in and comes out, whoever's it is, and Gemini Live's,
//! beside the turn-based use in [`crate::gemini_live`]: microphone audio and frames go up as they
//! come, and the model's voice, both sides' words, tool calls and interruptions come out as they
//! happen. OpenAI's is in [`crate::openai_live`].
//!
//! What goes where was measured on the real API, with `gemini-live-1` and `gemini-4-live`:
//! - a frame on the realtime video channel is seen, and counts about 264 tokens where the same
//!   JPEG in a content turn counts about 1100, so frames go on the video channel;
//! - a picture that is sent while the model waits for the result of a call is seen only when it is in
//!   the result itself ([`Held`]);
//! - a tool declared `BLOCKING` keeps the model from speaking of the result before it has one,
//!   and the server takes the call back when the user speaks; a `NON_BLOCKING` one stays
//!   pending through an interruption and the model goes on talking meanwhile;
//! - without context compression a session with video ends after two minutes (Google's
//!   documentation; not measured).
//!
//! rig-core holds the socket and reads the server's messages, as for the turn-based use; the
//! frames it has no request for are written here.

use std::collections::HashSet;
use std::ops::ControlFlow;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use rig_core::link::socket::Sockets;
use rig_core::live::{AudioFormat, LiveEvent, LiveMachine, LiveSetup as RigSetup, ReplyStatus};
use rig_core::providers::gemini::GeminiConfig;
use rig_core::providers::gemini::live::{ContextWindowCompression, GeminiLive, GeminiLiveEvent};
use rig_core::session::LinkSession;
use rig_tungstenite::TungsteniteClient;
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::gemini_live::{
    CANCELLATION, Cancelled, Ids, Screens, Shared, USAGE, Up, broken, closed, live_error, refused,
    reported, timeout,
};
use crate::{Error, Observation, Usage};

/// The sliding window a session gets when its model's configuration names none
/// (`extra.contextWindowCompression`): compress at 32,000 tokens, down to 16,000. At one frame a
/// second (264 tokens) and 25 tokens a second of audio that is the last minute or two of an
/// active session: what was on the screen before that is stale anyway, and every turn is
/// reported with the whole window as its input.
const COMPRESSION: ContextWindowCompression = ContextWindowCompression::new(32_000, 16_000);

/// What a streaming session is set up with.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveSetup {
    pub instructions: String,
    pub tools: Vec<LiveTool>,
    /// The handle of an earlier session ([`LiveOut::Resumable`]) to go on from: the server
    /// keeps that session's conversation. `None` starts a new one.
    pub resume: Option<String>,
}

/// A tool the model may call. The call comes out as [`LiveOut::ToolCall`] and is answered with
/// [`LiveIn::ToolResult`].
#[derive(Debug, Clone, PartialEq)]
pub struct LiveTool {
    pub name: String,
    pub description: String,
    /// The arguments' schema, as Gemini takes it: `{"type": "OBJECT", "properties": …}`.
    pub parameters: Value,
    /// The model waits for the result before it goes on, and the server takes the call back
    /// ([`LiveOut::Cancelled`]) when the user speaks meanwhile. Otherwise the model goes on
    /// hearing and talking while the call is pending, and an interruption leaves it pending.
    pub blocking: bool,
}

/// What is sent into a session. Nothing is sent before [`LiveOut::Ready`].
#[derive(Debug, Clone, PartialEq)]
pub enum LiveIn {
    /// Microphone samples: 16 kHz, mono, 16-bit little endian. Silence is sent too: the server
    /// closes a session that hears nothing from its client for two minutes.
    Audio(Bytes),
    /// The microphone was turned off: no audio comes until it is on again. The provider takes
    /// what it has heard as finished, where it would else wait for the silence after it.
    AudioEnd,
    /// What came of the model's voice and was not played yet is not played any more; `for_good`:
    /// nor is what is still to come of the reply. For a provider that is to be told how much of its
    /// voice was heard, where its reply is cut off: another is sent nothing.
    Hushed { for_good: bool },
    /// A JPEG of the screen. The provider takes at most one a second. One that is sent before the
    /// result of a call the model waits for is seen with that result.
    Frame(Bytes),
    /// Text from the user: a turn the model answers.
    Text(String),
    /// Text the model is to know and not to answer: it stays silent, and has it when asked.
    Note(String),
    /// A picture, with words about it, that the model is to know and not to answer, as a
    /// [`LiveIn::Note`]: what a tool shows besides its result is sent so before the result, and seen
    /// with it. It counts about four times what a frame on the video channel does, and is seen as
    /// sharply as it was sent.
    Picture { text: String, jpeg: Bytes },
    /// The result of a tool call that waits for one.
    ToolResult {
        call: String,
        /// The tool's name, as the call named it.
        name: String,
        output: String,
    },
}

/// What a session reports, in the order it happened.
#[derive(Debug, Clone, PartialEq)]
pub enum LiveOut {
    /// The session is set up: audio, frames and text may be sent.
    Ready,
    /// A piece of the model's voice: mono 16-bit little endian samples at `rate`. None comes
    /// for a reply after its interruption.
    Audio { reply: u64, rate: u32, pcm: Bytes },
    /// What the provider heard the user say; the pieces of one utterance add up.
    Heard(String),
    /// What reply `reply` says, a piece at a time, each with its own spaces.
    Said { reply: u64, text: String },
    /// The model calls a tool; `arguments` is JSON text.
    ToolCall {
        reply: u64,
        call: String,
        name: String,
        arguments: String,
    },
    /// The model begins reply `reply`, and makes it, with the calls in it, from what it was sent by
    /// now: of the pictures ([`LiveIn::Frame`]), the first `frames` of this session. What comes after that it
    /// sees with its next reply. A provider that shows its model the screen all the time does not say
    /// this.
    Looked { reply: u64, frames: u64 },
    /// The provider took these calls back: they are never answered.
    Cancelled(Vec<String>),
    /// The provider heard the user speak over the model and stopped its reply: what is queued
    /// of its voice is not to be played. The reply's end follows, as cut.
    Interrupted,
    /// A turn of the model ended.
    ReplyEnded { reply: u64, cut: bool },
    /// What the provider reported for a turn: its whole context as input.
    Usage(Usage),
    /// The provider will close the connection, in `time_left` when it says: open a session
    /// with the newest handle and go on there.
    GoAway { time_left: Option<Duration> },
    /// A handle to resume this session's conversation with ([`LiveSetup::resume`]); a newer one
    /// replaces the ones before.
    Resumable(String),
    /// The session is over, with the reason when it did not end by being dropped. Nothing
    /// follows.
    Ended(Option<Error>),
}

/// A running session. Dropping it leaves the provider: what was sent into it and is not written
/// yet does not go up.
pub struct LiveSession {
    pub input: UnboundedSender<LiveIn>,
    pub events: UnboundedReceiver<LiveOut>,
}

/// Dials and starts the task that runs the session; the first event is [`LiveOut::Ready`] or
/// the end.
pub(crate) fn open(shared: &Shared, setup: LiveSetup) -> Result<LiveSession, Error> {
    let declared: Vec<Value> = setup
        .tools
        .iter()
        .map(|tool| {
            json!({
                "name": tool.name,
                "description": tool.description,
                "parameters": tool.parameters,
                "behavior": if tool.blocking { "BLOCKING" } else { "NON_BLOCKING" },
            })
        })
        .collect();
    // rig's own tool list has no `behavior`, so the tools go in with the extra fields.
    let mut extra = shared.extra.clone().unwrap_or_else(|| json!({}));
    extra["tools"] = if declared.is_empty() {
        json!([])
    } else {
        json!([{"functionDeclarations": declared}])
    };
    let rig_setup = RigSetup {
        model: shared.config.model.clone(),
        instructions: setup.instructions,
        extra: Some(extra),
        ..RigSetup::default()
    };
    let mut live = GeminiLive::new(rig_setup)
        .with_resumption(true)
        .with_context_compression(shared.compression.unwrap_or(COMPRESSION));
    if let Some(handle) = setup.resume {
        live = live.with_resume(handle);
    }
    live.validate_setup()
        .map_err(|error| refused(format!("the Live setup: {error}")))?;
    let dial = GeminiConfig::new(shared.key.as_str())
        .with_base_url(&shared.config.base_url)
        .live_socket()
        .map_err(|error| refused(format!("the Live address: {error}")))?;
    let session = LinkSession::open(
        Screens { live },
        &Sockets::new(TungsteniteClient::new()),
        dial,
    );
    let (input, commands) = unbounded_channel();
    let (out, events) = unbounded_channel();
    let (key, prices) = (shared.key.clone(), shared.config.prices);
    let pictures = shared.config.observation != Some(Observation::A11yTree);
    let held = Held {
        tools: (setup.tools.iter())
            .filter(|tool| tool.blocking)
            .map(|tool| tool.name.clone())
            .collect(),
        ..Held::default()
    };
    let setup_within = Duration::from_millis(shared.config.limits.first_ms);
    tokio::spawn(async move {
        let end = run(
            session,
            commands,
            &out,
            &key,
            prices,
            setup_within,
            pictures,
            held,
        )
        .await;
        let _ = out.send(LiveOut::Ended(end));
    });
    Ok(LiveSession { input, events })
}

/// Runs the session until the provider ends it or its owner drops it; returns why it ended,
/// `None` when it was dropped. A session the provider has not set up `setup_within` of its
/// opening ends as timed out: a server may take the connection and the setup and answer nothing.
/// Without `pictures` the model is sent no picture, only the words about one.
async fn run(
    mut session: LinkSession<Screens>,
    mut commands: UnboundedReceiver<LiveIn>,
    out: &UnboundedSender<LiveOut>,
    key: &str,
    prices: Option<crate::Prices>,
    setup_within: Duration,
    pictures: bool,
    mut held: Held,
) -> Option<Error> {
    let clock = std::time::Instant::now();
    let setup_by = tokio::time::Instant::now() + setup_within;
    let mut ready = false;
    let mut failed = None;
    loop {
        if let Some(jpeg) = held.left.take() {
            match session.command(clock.elapsed(), frame(LiveIn::Frame(jpeg))) {
                Ok(ControlFlow::Continue(())) => {}
                Ok(ControlFlow::Break(())) => return Some(failed.unwrap_or_else(closed)),
                Err(error) => return Some(broken(&error, key)),
            }
        }
        let step = tokio::select! {
            // The owner's leaving is seen before anything more is written.
            biased;
            command = commands.recv() => match command {
                // What the owner sent before it left waits here too, and is not sent after it.
                Some(command) if !commands.is_closed() => match command {
                    LiveIn::Hushed { .. } => continue,
                    LiveIn::Frame(_) if !pictures => continue,
                    LiveIn::Picture { text, .. } if !pictures => {
                        session.command(clock.elapsed(), frame(LiveIn::Note(text)))
                    }
                    command => match held.goes(command) {
                        Some(up) => session.command(clock.elapsed(), up),
                        None => continue,
                    },
                },
                // The owner is gone: the socket is dropped with the session.
                _ => return None,
            },
            () = tokio::time::sleep_until(setup_by), if !ready => {
                return Some(timeout("late.not_set_up", setup_within));
            }
            step = session.turn(&clock) => step,
        };
        while let Some(event) = session.event() {
            let told = match event {
                LiveEvent::Ready { .. } => {
                    ready = true;
                    LiveOut::Ready
                }
                LiveEvent::Audio(chunk) => {
                    let AudioFormat::Pcm16 { rate } = chunk.format else {
                        continue;
                    };
                    LiveOut::Audio {
                        reply: chunk.reply,
                        rate: rate.get(),
                        pcm: chunk.data,
                    }
                }
                LiveEvent::Heard { text, .. } => LiveOut::Heard(text),
                LiveEvent::Said { reply, text, .. } => LiveOut::Said { reply, text },
                LiveEvent::ToolCall {
                    reply,
                    call,
                    name,
                    arguments,
                } => {
                    held.called(&call, &name);
                    LiveOut::ToolCall {
                        reply,
                        call,
                        name,
                        arguments,
                    }
                }
                LiveEvent::Raw(raw) if raw.kind == CANCELLATION => {
                    match serde_json::from_str(&raw.body) {
                        Ok(Cancelled {
                            tool_call_cancellation: Ids { ids },
                        }) => {
                            held.taken_back(&ids);
                            LiveOut::Cancelled(ids)
                        }
                        Err(_) => continue,
                    }
                }
                LiveEvent::PersonStarted { .. } => LiveOut::Interrupted,
                LiveEvent::ReplyEnded { reply, status, .. } => LiveOut::ReplyEnded {
                    reply,
                    cut: status == ReplyStatus::Cut,
                },
                LiveEvent::Raw(raw) if raw.kind == USAGE => match reported(&raw.body, prices) {
                    Some(usage) => LiveOut::Usage(usage),
                    None => continue,
                },
                LiveEvent::Native(GeminiLiveEvent::Resumable { handle }) => {
                    LiveOut::Resumable(handle)
                }
                LiveEvent::Native(GeminiLiveEvent::GoAway { time_left }) => {
                    LiveOut::GoAway { time_left }
                }
                LiveEvent::Error(error) => {
                    failed = Some(live_error(&error, key));
                    continue;
                }
                _ => continue,
            };
            if out.send(told).is_err() {
                return None;
            }
        }
        match step {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return Some(failed.unwrap_or_else(closed)),
            Err(error) => return Some(broken(&error, key)),
        }
    }
}

/// The pictures that come while the model waits for the result of a call. They go in the result. Sent by
/// themselves, on the video channel or in a content turn, they are not there for it when it goes on from
/// the result: it guesses what its click did, or stops. Of 11 lists of buttons, of which the screen names
/// the next after each click, `gemini-live-1` did one to its end that way, and each of 9 with the picture
/// in the result, 20 steps long too.
#[derive(Default)]
struct Held {
    /// The tools whose results the model waits for.
    tools: HashSet<String>,
    /// Their calls that have none yet.
    calls: HashSet<String>,
    /// Each with its words, in the order they came.
    pictures: Vec<(String, Bytes)>,
    /// The newest of the screen.
    screen: Option<Bytes>,
    /// One of the screen that no result takes any more.
    left: Option<Bytes>,
}

impl Held {
    fn called(&mut self, call: &str, tool: &str) {
        if self.tools.contains(tool) {
            self.calls.insert(call.into());
        }
    }

    /// The server takes these calls back: what was to go with their results goes by itself, as far as it
    /// is not about them.
    fn taken_back(&mut self, calls: &[String]) {
        for call in calls {
            self.calls.remove(call);
        }
        if self.calls.is_empty() {
            self.pictures.clear();
            self.left = self.screen.take();
        }
    }

    /// What of `input` goes up now.
    fn goes(&mut self, input: LiveIn) -> Option<Up> {
        match input {
            LiveIn::Frame(jpeg) if !self.calls.is_empty() => {
                self.screen = Some(jpeg);
                None
            }
            LiveIn::Picture { text, jpeg } if !self.calls.is_empty() => {
                self.pictures.push((text, jpeg));
                None
            }
            LiveIn::ToolResult { call, name, output } if self.calls.remove(&call) => {
                Some(self.result(&call, &name, output))
            }
            input => Some(frame(input)),
        }
    }

    /// A result with all that waits for one.
    fn result(&mut self, call: &str, name: &str, mut output: String) -> Up {
        let mut shown = Vec::new();
        for (text, jpeg) in self.pictures.drain(..) {
            output.push_str(&format!("\n\n{text}"));
            shown.push(jpeg);
        }
        if let Some(jpeg) = self.screen.take() {
            if !shown.is_empty() {
                output.push_str("\n\nThe last picture is the screen as it is now.");
            }
            shown.push(jpeg);
        }
        let mut response = json!({"id": call, "name": name, "response": {"output": output}});
        if !shown.is_empty() {
            let part = |jpeg: &Bytes| json!({"inlineData": {"mimeType": "image/jpeg", "data": STANDARD.encode(jpeg)}});
            response["parts"] = shown.iter().map(part).collect();
        }
        let sent = json!({"toolResponse": {"functionResponses": [response]}});
        Up::Frame(sent.to_string())
    }
}

/// The frame of one input, as Gemini Live reads it.
fn frame(input: LiveIn) -> Up {
    match input {
        LiveIn::Audio(samples) => Up::Mic(
            json!({"realtimeInput": {"audio": {
                "mimeType": "audio/pcm;rate=16000",
                "data": STANDARD.encode(&samples),
            }}})
            .to_string(),
        ),
        // For a session whose turns the server's own detection of speech begins and ends, as all
        // are here (`RealtimeInputConfig` of the Live API); audio after it reopens the stream.
        LiveIn::AudioEnd => {
            Up::MicEnd(json!({"realtimeInput": {"audioStreamEnd": true}}).to_string())
        }
        LiveIn::Hushed { .. } => unreachable!("Gemini paces its voice itself, and is not told"),
        LiveIn::Frame(jpeg) => Up::Frame(
            json!({"realtimeInput": {"video": {
                "mimeType": "image/jpeg",
                "data": STANDARD.encode(&jpeg),
            }}})
            .to_string(),
        ),
        LiveIn::Text(text) => Up::Frame(
            json!({"clientContent": {
                "turns": [{"role": "user", "parts": [{"text": text}]}],
                "turnComplete": true,
            }})
            .to_string(),
        ),
        LiveIn::Note(text) => Up::Frame(
            json!({"clientContent": {
                "turns": [{"role": "user", "parts": [{"text": text}]}],
                "turnComplete": false,
            }})
            .to_string(),
        ),
        LiveIn::Picture { text, jpeg } => Up::Frame(
            json!({"clientContent": {
                "turns": [{"role": "user", "parts": [
                    {"text": text},
                    {"inlineData": {"mimeType": "image/jpeg", "data": STANDARD.encode(&jpeg)}},
                ]}],
                "turnComplete": false,
            }})
            .to_string(),
        ),
        LiveIn::ToolResult { call, name, output } => Up::Frame(
            json!({"toolResponse": {"functionResponses": [
                {"id": call, "name": name, "response": {"output": output}}
            ]}})
            .to_string(),
        ),
    }
}
