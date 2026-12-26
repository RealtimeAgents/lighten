//! A voice session on OpenAI's Realtime API, with the same [`LiveIn`] and [`LiveOut`] as one of
//! Gemini Live's ([`crate::live`]).
//!
//! Written from OpenAI's documentation (`openai-live.json` names the pages). What OpenAI does otherwise than
//! Gemini is made up for here, so that whoever holds the session need not know whose it is:
//! - it takes sound at 24 kHz only;
//! - it has no channel for video: a picture is an item of the conversation, and is billed with
//!   every reply for as long as it is there. So one picture of the screen is kept, the newest. It
//!   goes up when a reply may be near: while the user speaks, and before a reply is asked for;
//! - one reply is made at a time, from what the conversation held when it was begun
//!   ([`LiveOut::Looked`]). What is sent meanwhile waits for its end, or the request for the next one
//!   would be refused;
//! - over a WebSocket it does not know how much of its voice was heard, and sends it faster than it
//!   is played. A reply ends here ([`LiveOut::ReplyEnded`]) when it has been played, as Gemini's do;
//!   one that is cut off is cut in the conversation too, where the user stopped hearing it;
//! - it takes no call back when the user speaks: the calls of a tool that is to block are taken back
//!   here;
//! - a session lasts 60 minutes at most and cannot be resumed. The handle to go on from is what
//!   was said, which a new session is told as its conversation so far.
//!
//! rig-core's machine for this API holds the socket and the setup, numbers the replies, reads
//! sound, words and calls, and works out where a cut goes. It has no request for a picture, for
//! text that is not to be answered or for a reply by itself, and passes on neither usage nor the
//! session's end: those frames are written and read here.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::ControlFlow;
use std::sync::LazyLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use rig_core::completion::ToolDefinition;
use rig_core::link::socket::Sockets;
use rig_core::live::{
    AudioFormat, ErrorPolicy, LiveControl, LiveError, LiveEvent, LiveInput, LiveLane, LiveMachine,
    LiveMedia, LiveOptions, LiveSetup as RigSetup, LiveSocket, RawFrame, ReplyStatus,
};
use rig_core::providers::openai::OpenAIConfig;
use rig_core::providers::openai::realtime::{Realtime, RealtimeControl};
use rig_core::session::{Input, LinkSession, Machine, Turn, Tx};
use rig_tungstenite::TungsteniteClient;
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Resampler};
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::Instant;

use crate::archive;
use crate::client::{merge, priced};
use crate::config::{ModelConfig, Observation, Prices};
use crate::gemini_live::{broken, closed, live_error, refused, timeout};
use crate::live::{LiveIn, LiveOut, LiveSession, LiveSetup};
use crate::{Error, ErrorKind, Usage};

static SHIPPED: LazyLock<Shipped> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../openai-live.json")).expect("the shipped file reads")
});

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shipped {
    #[serde(rename = "about")]
    _about: IgnoredAny,
    session: Value,
    transcription_usd_per_minute: HashMap<String, f64>,
}

/// What a microphone gives ([`LiveIn::Audio`]), and what the API takes.
const HEARD_RATE: usize = 16_000;
const SENT_RATE: usize = 24_000;
/// The microphone's samples are converted so many at a time: 20 ms.
const PIECE: usize = 320;
/// After the microphone went off the API hears silence for so long, and takes what was said as
/// finished: longer than its detection of speech waits (half a second, unless it is told otherwise).
const SILENCE: Duration = Duration::from_secs(1);
/// So many characters of the talk go into a new session: some 3,000 tokens.
const TOLD_AGAIN: usize = 12_000;
/// A session is left for a new one this long before its end, once nobody speaks and nothing is
/// under way; and this long before it whatever is.
const LEAVES: Duration = Duration::from_secs(120);
const LEAVES_AT_ONCE: Duration = Duration::from_secs(10);
/// The event id of the requests for a reply, by which a refusal of one is known. One is out at a
/// time.
const ASKING: &str = "ra-reply";
/// What the model reads as the result of a call that was taken back.
const TAKEN_BACK: &str = "Taken back: the user spoke before it was done.";

/// The server's messages that rig reads for itself, or not at all, and are passed on as they come.
const PASSED_ON: [&str; 6] = [
    "session.created",
    "input_audio_buffer.committed",
    "conversation.item.input_audio_transcription.completed",
    "conversation.item.input_audio_transcription.failed",
    "response.done",
    "error",
];

/// Dials and starts the task that runs the session; the first event is [`LiveOut::Ready`] or the
/// end.
pub(crate) fn open(
    config: &ModelConfig,
    key: &str,
    setup: LiveSetup,
) -> Result<LiveSession, Error> {
    let mut extra = SHIPPED.session.clone();
    if let Some(own) = &config.extra {
        merge(&mut extra, own.clone());
    }
    let writes = extra.pointer("/audio/input/transcription/model");
    let writes = writes.and_then(Value::as_str);
    let written_usd = writes.and_then(|model| SHIPPED.transcription_usd_per_minute.get(model));
    let blocking = setup.tools.iter().filter(|tool| tool.blocking);
    let mut talk = Talk {
        blocking: blocking.map(|tool| tool.name.clone()).collect(),
        // One of another provider's, after the model's entry was changed, tells nothing here.
        said: (setup.resume.as_deref())
            .and_then(|handle| serde_json::from_str(handle).ok())
            .unwrap_or_default(),
        pictures: config.observation != Some(Observation::A11yTree),
        prices: config.prices,
        writes: writes.is_some(),
        written_usd: written_usd.copied(),
        key: key.to_owned(),
        ..Talk::default()
    };
    for (who, text) in talk.said.clone() {
        talk.add(message(who, &text));
    }
    let tools = setup.tools.into_iter().map(|tool| {
        let name = tool.name.as_str().try_into();
        let name = name.map_err(|_| refused("a tool without a name".into()))?;
        Ok(ToolDefinition::new(
            name,
            tool.description,
            json_schema(tool.parameters),
        ))
    });
    let live = Realtime::new(RigSetup {
        model: config.model.clone(),
        instructions: setup.instructions,
        tools: tools.collect::<Result<_, Error>>()?,
        extra: Some(extra),
        ..RigSetup::default()
    });
    // Most errors leave the session as it was: which do not is seen in `Talk::refusal`.
    let live = live.with_options(LiveOptions {
        error_policy: ErrorPolicy::survive_all(),
        ..LiveOptions::default()
    });
    live.validate_setup()
        .map_err(|error| refused(format!("the session's setup: {error}")))?;
    let dial = OpenAIConfig::new(key)
        .with_base_url(&config.base_url)
        .realtime_socket(&config.model)
        .map_err(|error| refused(format!("the session's address: {error}")))?;
    let session = LinkSession::open(
        Whole { live },
        &Sockets::new(TungsteniteClient::new()),
        dial,
    );
    let (input, commands) = unbounded_channel();
    let (out, events) = unbounded_channel();
    let setup_within = Duration::from_millis(config.limits.first_ms);
    tokio::spawn(async move {
        let end = run(session, commands, &out, &mut talk, setup_within).await;
        let _ = out.send(LiveOut::Ended(end));
    });
    Ok(LiveSession { input, events })
}

/// A schema as OpenAI reads it: the names of the types, which come as Gemini writes them, in lower
/// case.
fn json_schema(mut schema: Value) -> Value {
    fn lower(schema: &mut Value) {
        match schema {
            Value::Object(fields) => {
                if let Some(Value::String(kind)) = fields.get_mut("type") {
                    kind.make_ascii_lowercase();
                }
                fields.values_mut().for_each(lower);
            }
            Value::Array(items) => items.iter_mut().for_each(lower),
            _ => {}
        }
    }
    lower(&mut schema);
    schema
}

/// Runs the session until the provider ends it or its owner drops it; returns why it ended, `None`
/// when it was dropped. One that is not set up `setup_within` of its opening ends as timed out.
async fn run(
    mut session: LinkSession<Whole>,
    mut commands: UnboundedReceiver<LiveIn>,
    out: &UnboundedSender<LiveOut>,
    talk: &mut Talk,
    setup_within: Duration,
) -> Option<Error> {
    let clock = std::time::Instant::now();
    let setup_by = Instant::now() + setup_within;
    loop {
        let due = talk.due();
        let step = tokio::select! {
            // The owner's leaving is seen before anything more is written.
            biased;
            command = commands.recv() => match command {
                // What the owner sent before it left waits here too, and is not sent after it.
                Some(command) if !commands.is_closed() => {
                    talk.send(command);
                    Ok(ControlFlow::Continue(()))
                }
                _ => return None,
            },
            () = tokio::time::sleep_until(setup_by), if !talk.ready => {
                return Some(timeout("late.not_set_up", setup_within));
            }
            () = tokio::time::sleep_until(due.unwrap_or(setup_by)), if due.is_some() => {
                talk.is_due();
                Ok(ControlFlow::Continue(()))
            }
            step = session.turn(&clock) => step,
        };
        loop {
            while let Some(event) = session.event() {
                talk.hear(event);
            }
            if talk.up.is_empty() {
                break;
            }
            for up in std::mem::take(&mut talk.up) {
                match session.command(clock.elapsed(), up) {
                    Ok(ControlFlow::Continue(())) => {}
                    Ok(ControlFlow::Break(())) => return Some(closed()),
                    Err(error) => return Some(broken(&error, &talk.key)),
                }
            }
        }
        for told in talk.told.drain(..) {
            if out.send(told).is_err() {
                return None;
            }
        }
        if let Some(error) = talk.over.take() {
            return Some(error);
        }
        match step {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => {
                return Some(talk.closing.take().unwrap_or_else(closed));
            }
            Err(error) => return Some(broken(&error, &talk.key)),
        }
    }
}

/// rig's machine for the API, with what it has no request for, and what it does not pass on
/// ([`PASSED_ON`]).
struct Whole {
    live: Realtime,
}

enum Up {
    /// The microphone's sound, as the API takes it. rig drops what the link has not taken in time.
    Mic(Bytes),
    /// A whole frame that comes after all of that sound.
    AfterMic(String),
    /// A whole frame.
    Frame(String),
    /// The user has heard so much of a reply, and hears no more of it.
    Cut { reply: u64, heard: Duration },
}

impl Machine for Whole {
    type Link = LiveSocket;
    type Command = Up;
    type Event = LiveEvent;

    fn step(
        &mut self,
        now: Duration,
        input: Input<Up, LiveSocket>,
        out: &mut Tx<LiveSocket, LiveEvent>,
    ) -> Turn {
        let mut passed_on = None;
        let input: Input<LiveInput<RealtimeControl>, LiveSocket> = match input {
            Input::Command(Up::Mic(sound)) => Input::Command(LiveMedia::Audio(sound).into()),
            Input::Command(Up::AfterMic(frame)) => {
                out.send(LiveLane::Audio, frame)?;
                return Ok(ControlFlow::Continue(()));
            }
            Input::Command(Up::Frame(frame)) => {
                out.send(LiveLane::Control, frame)?;
                return Ok(ControlFlow::Continue(()));
            }
            Input::Command(Up::Cut { reply, heard }) => {
                let cut = LiveControl::Cut {
                    reply,
                    played: heard,
                };
                Input::Command(LiveInput::Control(self.live.next_command_id(), cut))
            }
            Input::Frame(lane, frame) => {
                passed_on = passes_on(&frame);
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
        // After what the frame did.
        if let Some(frame) = passed_on {
            out.emit(LiveEvent::Raw(frame))?;
        }
        Ok(turn)
    }

    fn deadline(&self) -> Option<Duration> {
        self.live.deadline()
    }
}

fn passes_on(frame: &str) -> Option<RawFrame> {
    #[derive(Deserialize)]
    struct Named {
        r#type: String,
    }
    // Most frames are sound, and long: only one that has such a name somewhere is read.
    if !PASSED_ON.iter().any(|name| frame.contains(name)) {
        return None;
    }
    let Named { r#type: kind } = serde_json::from_str(frame).ok()?;
    PASSED_ON.contains(&kind.as_str()).then(|| RawFrame {
        kind,
        body: frame.to_owned(),
    })
}

/// Who said something, as the API calls them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Who {
    User,
    Assistant,
}

/// The reply the server is making.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Making {
    /// Asked for, and not begun.
    Asked,
    Reply(u64),
}

/// A call that waits for its result.
struct Call {
    id: String,
    reply: u64,
    blocking: bool,
}

/// Where the conversation stands. It takes what comes from both sides and leaves what is to go to
/// each: `up` to the server, `told` to the session's owner.
#[derive(Default)]
struct Talk {
    ready: bool,
    up: Vec<Up>,
    told: Vec<LiveOut>,
    mic: Mic,
    /// The user speaks, as the server hears it.
    speaking: bool,
    making: Option<Making>,
    /// Something was sent that is to be answered, and no reply has been asked for since.
    wants: bool,
    /// Items of the conversation that wait for the end of the reply the server is making.
    waiting: Vec<String>,
    /// The newest picture of the screen, while the conversation does not have it.
    picture: Option<Bytes>,
    /// How many pictures came, and which of them the conversation has.
    pictures_came: u64,
    shown: Option<u64>,
    calls: Vec<Call>,
    voice: Voice,
    /// The server has ended this reply; the user still hears it.
    ending: Option<u64>,
    /// The server has something the user said, and has not written it down yet: what the model says
    /// to it waits here, so that both are told in their order.
    unwritten: bool,
    words: Vec<(u64, String)>,
    /// The utterance being written down, and how much of it was told.
    writing: (Option<String>, String),
    /// What was said, oldest first: what a new session is told ([`LiveOut::Resumable`]).
    said: Vec<(Who, String)>,
    /// The reply whose words are the last of `said`.
    saying: Option<u64>,
    /// When the server ends the session.
    expires: Option<Instant>,
    /// The session is over, because of this.
    over: Option<Error>,
    /// What the server said when it closed the connection.
    closing: Option<Error>,

    // What it was set up with.
    blocking: HashSet<String>,
    pictures: bool,
    prices: Option<Prices>,
    /// The user's speech is written down; and what a minute of that costs, in dollars.
    writes: bool,
    written_usd: Option<f64>,
    key: String,
}

impl Talk {
    // ---- from the owner ----

    fn send(&mut self, input: LiveIn) {
        match input {
            LiveIn::Audio(sound) => {
                let sound = self.mic.converted(&sound);
                if !sound.is_empty() {
                    self.up.push(Up::Mic(sound));
                }
            }
            LiveIn::AudioEnd => {
                let silence = vec![0; SENT_RATE * 2 * SILENCE.as_secs() as usize];
                let silence = STANDARD.encode(silence);
                let append = json!({"type": "input_audio_buffer.append", "audio": silence});
                self.up.push(Up::AfterMic(append.to_string()));
            }
            LiveIn::Frame(jpeg) => {
                self.pictures_came += 1;
                self.picture = self.pictures.then_some(jpeg);
                self.goes_up();
            }
            LiveIn::Text(text) => {
                self.said.push((Who::User, text.clone()));
                self.saying = None;
                self.add(message(Who::User, &text));
                self.wants = true;
                self.goes_up();
            }
            LiveIn::Note(text) => {
                self.add(message(Who::User, &text));
                self.goes_up();
            }
            LiveIn::Picture { text, jpeg } => {
                let mut item = message(Who::User, &text);
                if self.pictures {
                    let content = item["content"]
                        .as_array_mut()
                        .expect("it was made with one");
                    content.push(image(&jpeg));
                }
                self.add(item);
                self.goes_up();
            }
            LiveIn::ToolResult { call, output, .. } => {
                self.add(result(&call, &output));
                let made_by = self.calls.iter().find(|one| one.id == call);
                let reply = made_by.map(|one| one.reply);
                self.calls.retain(|one| one.id != call);
                // The model goes on once it has the results of all it called for at once.
                self.wants |= !self.calls.iter().any(|one| Some(one.reply) == reply);
                self.goes_up();
            }
            LiveIn::Hushed { for_good } => {
                self.voice.hush(Instant::now());
                if for_good {
                    self.cut();
                }
            }
        }
    }

    fn add(&mut self, item: Value) {
        let create = json!({"type": "conversation.item.create", "item": item});
        self.waiting.push(create.to_string());
    }

    /// Sends what waits, unless the server is at a reply: it would not see it, and refuse to begin
    /// another. With it goes the newest picture, when a reply comes next; and the request for that
    /// reply, which the server makes by itself after the user has spoken.
    fn goes_up(&mut self) {
        if !self.ready || self.making.is_some() {
            return;
        }
        self.up.extend(self.waiting.drain(..).map(Up::Frame));
        if !self.speaking && !self.wants {
            return;
        }
        if let Some(jpeg) = self.picture.take() {
            let id = |number: u64| format!("ra-screen-{number}");
            let number = self.pictures_came;
            let item = json!({
                "id": id(number), "type": "message", "role": "user", "content": [image(&jpeg)],
            });
            let create = json!({"type": "conversation.item.create", "item": item});
            self.up.push(Up::Frame(create.to_string()));
            if let Some(before) = self.shown.replace(number) {
                let delete = json!({"type": "conversation.item.delete", "item_id": id(before)});
                self.up.push(Up::Frame(delete.to_string()));
            }
        }
        if self.wants && !self.speaking {
            self.wants = false;
            self.making = Some(Making::Asked);
            let create = json!({"type": "response.create", "event_id": ASKING});
            self.up.push(Up::Frame(create.to_string()));
        }
    }

    // ---- from the server ----

    fn hear(&mut self, event: LiveEvent) {
        match event {
            LiveEvent::Ready { .. } => {
                self.ready = true;
                self.told.push(LiveOut::Ready);
                self.told.push(self.handle());
                self.goes_up();
            }
            LiveEvent::PersonStarted { .. } => self.is_spoken_to(),
            LiveEvent::PersonStopped => self.speaking = false,
            LiveEvent::Heard {
                item, text, done, ..
            } => self.is_written(item, text, done),
            LiveEvent::ReplyStarted { reply } => {
                if let Some(before) = self.ending.take() {
                    self.ended(before, false);
                }
                self.making = Some(Making::Reply(reply));
                // It answers all that the conversation has by now.
                self.wants &= !self.waiting.is_empty();
                let frames = match self.pictures {
                    true => self.shown.unwrap_or(0),
                    false => self.pictures_came,
                };
                self.told.push(LiveOut::Looked { reply, frames });
            }
            LiveEvent::Audio(chunk) => {
                let AudioFormat::Pcm16 { rate } = chunk.format else {
                    return;
                };
                let lasts = chunk.format.duration(chunk.data.len() as u64);
                self.voice.came(chunk.reply, lasts, Instant::now());
                self.told.push(LiveOut::Audio {
                    reply: chunk.reply,
                    rate: rate.get(),
                    pcm: chunk.data,
                });
            }
            LiveEvent::Said {
                reply,
                text,
                done: false,
                ..
            } => {
                self.words.push((reply, text));
                if !self.unwritten {
                    self.words_are_told();
                }
            }
            LiveEvent::ToolCall {
                reply,
                call,
                name,
                arguments,
            } => {
                self.words_are_told();
                self.calls.push(Call {
                    id: call.clone(),
                    reply,
                    blocking: self.blocking.contains(&name),
                });
                self.told.push(LiveOut::ToolCall {
                    reply,
                    call,
                    name,
                    arguments,
                });
            }
            LiveEvent::ReplyEnded { reply, status, .. } => {
                self.making = None;
                match status {
                    ReplyStatus::Cut => self.ended(reply, true),
                    _ => self.ending = Some(reply),
                }
                self.goes_up();
            }
            LiveEvent::Raw(frame) => {
                if let Ok(message) = serde_json::from_str(&frame.body) {
                    self.reads(&frame.kind, &message);
                }
            }
            LiveEvent::Error(error @ LiveError::Closed { .. }) => {
                self.closing = Some(live_error(&error, &self.key));
            }
            _ => {}
        }
    }

    /// One of [`PASSED_ON`].
    fn reads(&mut self, kind: &str, message: &Value) {
        match kind {
            "session.created" => {
                let expires = message["session"]["expires_at"].as_u64();
                let now = SystemTime::now().duration_since(UNIX_EPOCH);
                let now = now.unwrap_or_default().as_secs();
                let left = expires.and_then(|expires| expires.checked_sub(now));
                self.expires = left.map(|left| Instant::now() + Duration::from_secs(left));
            }
            "input_audio_buffer.committed" => self.unwritten = self.writes,
            "conversation.item.input_audio_transcription.completed" => {
                let seconds = message["usage"]["seconds"].as_f64();
                let cost = seconds.zip(self.written_usd);
                if let Some((seconds, usd_per_minute)) = cost {
                    self.told.push(LiveOut::Usage(Usage {
                        input_tokens: 0,
                        cached_input_tokens: 0,
                        output_tokens: 0,
                        cost_usd: Some(seconds / 60.0 * usd_per_minute),
                    }));
                }
            }
            "conversation.item.input_audio_transcription.failed" => {
                self.unwritten = false;
                self.words_are_told();
            }
            "response.done" => {
                let response = &message["response"];
                if let Some(usage) = used(&response["usage"], self.prices) {
                    self.told.push(LiveOut::Usage(usage));
                }
                if response["status"] == "failed" {
                    self.over = Some(self.failure(&response["status_details"]["error"]));
                }
            }
            _ => self.refusal(&message["error"]),
        }
    }

    /// The server's `error`. Most say that one of our messages did nothing, and the session goes on:
    /// it had no reply to cancel any more, or less sound to cut than there was. It is over with
    /// one that comes before it is set up, one that is not about a message of ours (a limit, a
    /// failure of the server's), and one that refuses a reply, or the user would wait for it in vain;
    /// but not when the server had just begun one by itself: ours is asked for after that.
    fn refusal(&mut self, error: &Value) {
        let of_ours = error["type"] == "invalid_request_error";
        let asking = error["event_id"] == ASKING;
        match self.making {
            Some(Making::Reply(_)) if asking => self.wants = true,
            _ if !self.ready || !of_ours || asking => self.over = Some(self.failure(error)),
            _ => {}
        }
    }

    fn failure(&self, error: &Value) -> Error {
        let word = |name: &str| error[name].as_str().unwrap_or_default();
        let (kind, code) = (word("type"), word("code"));
        let named = |what: &str| kind.contains(what) || code.contains(what);
        let kind = match () {
            () if named("insufficient_quota") || named("rate_limit") => ErrorKind::RateLimited,
            () if named("server_error") => ErrorKind::Server,
            () => ErrorKind::Refused,
        };
        let message = archive::without(&self.key, word("message"));
        let detail: String = format!("{message} ({code})").chars().take(400).collect();
        Error {
            message: Some(message.into()),
            ..Error::new(kind, detail)
        }
    }

    // ---- turns ----

    /// The server hears the user begin to speak. It stops the reply it is making and begins another
    /// when they have finished.
    fn is_spoken_to(&mut self) {
        self.words_are_told();
        let taken = self.calls.extract_if(.., |call| call.blocking);
        let taken: Vec<String> = taken.map(|call| call.id).collect();
        for call in &taken {
            self.add(result(call, TAKEN_BACK));
        }
        if !taken.is_empty() {
            self.told.push(LiveOut::Cancelled(taken));
        }
        self.cut();
        self.speaking = true;
        self.wants = false;
        self.goes_up();
    }

    /// Cuts off all of the model's voice that was not heard: of the reply under way and of those the
    /// server has ended.
    fn cut(&mut self) {
        let mut cut = self.voice.heard(Instant::now());
        self.voice = Voice::default();
        let making = match self.making {
            Some(Making::Reply(reply)) => Some(reply),
            _ => None,
        };
        cut.retain(|part| part.heard < part.came || making == Some(part.reply));
        if let Some(reply) = making
            && !cut.iter().any(|part| part.reply == reply)
        {
            cut.push(Part {
                reply,
                came: Duration::ZERO,
                heard: Duration::ZERO,
            });
        }
        if !cut.is_empty() {
            self.told.push(LiveOut::Interrupted);
        }
        for part in &cut {
            self.up.push(Up::Cut {
                reply: part.reply,
                heard: part.heard,
            });
            self.said_only(part);
        }
        // The server ended this one before; the others' ends are still to come from it.
        if let Some(reply) = self.ending.take() {
            let whole = !cut.iter().any(|part| part.reply == reply);
            self.ended(reply, !whole);
        }
    }

    /// Of the words of a reply that was cut, the share that was heard stays. The server cannot tell
    /// either which words belong to which moment of the sound.
    fn said_only(&mut self, part: &Part) {
        if self.saying != Some(part.reply) {
            return;
        }
        let Some((_, text)) = self.said.last_mut() else {
            return;
        };
        let share = part.heard.as_secs_f64() / part.came.as_secs_f64().max(f64::MIN_POSITIVE);
        let stays = (text.chars().count() as f64 * share) as usize;
        *text = text.chars().take(stays).collect();
        if text.is_empty() {
            self.said.pop();
        }
        self.saying = None;
    }

    /// What the user said, written down: in pieces, or whole at its end.
    fn is_written(&mut self, item: Option<String>, text: String, done: bool) {
        if self.writing.0 != item {
            self.writing = (item, String::new());
        }
        let told = &mut self.writing.1;
        // At the end the whole comes once more.
        let piece = match done {
            true => text.strip_prefix(told.as_str()).unwrap_or_default(),
            false => text.as_str(),
        };
        if !piece.is_empty() {
            let begins = told.is_empty();
            told.push_str(piece);
            let mut piece = piece.to_owned();
            self.saying = None;
            match self.said.last_mut() {
                Some((Who::User, said)) => {
                    // Two utterances with no answer between them.
                    if begins {
                        piece.insert(0, ' ');
                    }
                    said.push_str(&piece);
                }
                _ => self.said.push((Who::User, piece.clone())),
            }
            self.told.push(LiveOut::Heard(piece));
        }
        if done {
            self.unwritten = false;
            self.words_are_told();
        }
    }

    /// The model's words that waited for the user's.
    fn words_are_told(&mut self) {
        for (reply, text) in std::mem::take(&mut self.words) {
            match self.said.last_mut() {
                Some((_, said)) if self.saying == Some(reply) => said.push_str(&text),
                _ => self.said.push((Who::Assistant, text.clone())),
            }
            self.saying = Some(reply);
            self.told.push(LiveOut::Said { reply, text });
        }
    }

    fn ended(&mut self, reply: u64, cut: bool) {
        self.words_are_told();
        self.told.push(LiveOut::ReplyEnded { reply, cut });
        self.told.push(self.handle());
    }

    /// The end of the talk, for a session after this one.
    fn handle(&self) -> LiveOut {
        let mut room = TOLD_AGAIN;
        let fits = self.said.iter().rev().take_while(|(_, text)| {
            let length = text.chars().count();
            let fits = length <= room;
            room = room.saturating_sub(length);
            fits
        });
        let mut last: Vec<_> = fits.collect();
        last.reverse();
        LiveOut::Resumable(json!(last).to_string())
    }

    // ---- time ----

    /// When something is due by itself.
    fn due(&self) -> Option<Instant> {
        let played = (self.ending).map(|_| self.voice.until.unwrap_or_else(Instant::now));
        played.into_iter().chain(self.leaves()).min()
    }

    fn is_due(&mut self) {
        let now = Instant::now();
        if self.voice.until.is_none_or(|until| until <= now)
            && let Some(reply) = self.ending.take()
        {
            self.ended(reply, false);
        }
        if self.leaves().is_some_and(|at| now >= at) {
            let left = self.expires.take().map(|end| end - now);
            self.told.push(LiveOut::GoAway { time_left: left });
        }
    }

    /// When the session is to be left.
    fn leaves(&self) -> Option<Instant> {
        let busy = self.speaking
            || self.making.is_some()
            || self.ending.is_some()
            || !self.calls.is_empty();
        let before = if busy { LEAVES_AT_ONCE } else { LEAVES };
        let end = self.expires.filter(|_| self.ready)?;
        end.checked_sub(before)
    }
}

/// How far the user has heard the model's voice. The server sends it faster than it is played: what
/// came is played from when it came, one piece after the other.
#[derive(Default)]
struct Voice {
    /// Oldest first, but for those of which nothing is left to be heard.
    parts: VecDeque<Part>,
    /// When all that came will have been played.
    until: Option<Instant>,
}

/// A reply's voice.
#[derive(Debug, Clone, Copy)]
struct Part {
    reply: u64,
    came: Duration,
    /// How much of it was heard when it fell silent ([`LiveIn::Hushed`]); all, until then.
    heard: Duration,
}

impl Voice {
    fn came(&mut self, reply: u64, lasts: Duration, now: Instant) {
        let until = self.until.unwrap_or(now).max(now);
        if until == now {
            // What came before has been heard.
            self.parts.retain(|part| part.reply == reply);
        }
        self.until = Some(until + lasts);
        match self.parts.back_mut().filter(|part| part.reply == reply) {
            Some(part) => part.came += lasts,
            None => self.parts.push_back(Part {
                reply,
                came: lasts,
                heard: Duration::MAX,
            }),
        }
    }

    /// Each reply with how much of it was heard by now.
    fn heard(&self, now: Instant) -> Vec<Part> {
        let mut left = (self.until).map_or(Duration::ZERO, |until| until - now);
        let newest_first = self.parts.iter().rev().map(|part| {
            let unheard = left.min(part.came);
            left -= unheard;
            Part {
                heard: part.heard.min(part.came - unheard),
                ..*part
            }
        });
        newest_first.collect()
    }

    /// What is still to be played is not.
    fn hush(&mut self, now: Instant) {
        self.parts = self.heard(now).into_iter().rev().collect();
        self.until = Some(now);
    }
}

/// Converts what the microphone gives to what the API takes.
struct Mic {
    converts: Fft<f32>,
    /// Samples that do not fill a piece yet.
    left: Vec<f32>,
}

impl Default for Mic {
    fn default() -> Self {
        let converts = Fft::new(HEARD_RATE, SENT_RATE, PIECE, 1, FixedSync::Input);
        Self {
            converts: converts.expect("these rates have a common part"),
            left: Vec::new(),
        }
    }
}

impl Mic {
    fn converted(&mut self, sound: &[u8]) -> Bytes {
        let samples = sound.as_chunks().0.iter();
        self.left
            .extend(samples.map(|two| f32::from(i16::from_le_bytes(*two)) / 32768.0));
        let whole = self.left.len() - self.left.len() % PIECE;
        let mut made = Vec::with_capacity(whole * 3);
        for piece in self.left.drain(..whole).as_slice().chunks(PIECE) {
            let piece = InterleavedSlice::new(piece, 1, PIECE).expect("a piece has its length");
            let piece = self.converts.process(&piece, None);
            let piece = piece.expect("a piece is as long as it is to be");
            for sample in piece.take_data() {
                // A cast keeps to what an i16 holds.
                made.extend_from_slice(&((sample * 32768.0) as i16).to_le_bytes());
            }
        }
        made.into()
    }
}

fn message(who: Who, text: &str) -> Value {
    let kind = match who {
        Who::User => "input_text",
        Who::Assistant => "output_text",
    };
    json!({"type": "message", "role": who, "content": [{"type": kind, "text": text}]})
}

fn image(jpeg: &[u8]) -> Value {
    let url = format!("data:image/jpeg;base64,{}", STANDARD.encode(jpeg));
    json!({"type": "input_image", "image_url": url})
}

fn result(call: &str, output: &str) -> Value {
    json!({"type": "function_call_output", "call_id": call, "output": output})
}

/// What a reply used, at the model's prices: `response.done` says how many tokens were of which
/// kind, and how many of each came from the cache. Without prices by kind every token costs
/// `input`, `cached_input` or `output`.
fn used(usage: &Value, prices: Option<Prices>) -> Option<Usage> {
    #[derive(Deserialize)]
    struct Used {
        input_tokens: u64,
        output_tokens: u64,
        #[serde(default)]
        input_token_details: Details,
        #[serde(default)]
        output_token_details: Kinds,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Details {
        cached_tokens: u64,
        cached_tokens_details: Kinds,
        #[serde(flatten)]
        kinds: Kinds,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Kinds {
        text_tokens: u64,
        audio_tokens: u64,
        image_tokens: u64,
    }
    impl Kinds {
        /// Each kind at its price.
        fn cost(&self, [text, audio, image]: [f64; 3]) -> f64 {
            self.text_tokens as f64 * text
                + self.audio_tokens as f64 * audio
                + self.image_tokens as f64 * image
        }

        fn count(&self) -> u64 {
            self.text_tokens + self.audio_tokens + self.image_tokens
        }
    }
    let used = Used::deserialize(usage).ok()?;
    let (input, output) = (used.input_tokens, used.output_tokens);
    let (read, written) = (&used.input_token_details, &used.output_token_details);
    let cached = read.cached_tokens;
    let cost = |prices: Prices| {
        let Some(kinds) = prices.kinds else {
            return priced(prices, input, cached, output);
        };
        let full = [kinds.input_text, kinds.input_audio, kinds.input_image];
        // What is read from the cache is among the counts of its kind.
        let less = kinds.cached.map_or([0.0; 3], |cached| {
            [
                kinds.input_text - cached.text,
                kinds.input_audio - cached.audio,
                kinds.input_image - cached.image,
            ]
        });
        let unnamed = input.saturating_sub(read.kinds.count()) as f64 * prices.input
            + output.saturating_sub(written.count()) as f64 * prices.output;
        (read.kinds.cost(full) - read.cached_tokens_details.cost(less)
            + written.cost([kinds.output_text, kinds.output_audio, 0.0])
            + unnamed)
            / 1e6
    };
    Some(Usage {
        input_tokens: input,
        cached_input_tokens: cached,
        output_tokens: output,
        cost_usd: prices.map(cost),
    })
}
