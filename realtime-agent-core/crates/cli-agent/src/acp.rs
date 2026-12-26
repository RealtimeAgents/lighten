//! A client of the Agent Client Protocol, version 1, over the standard input and output of the
//! agent's process: JSON-RPC 2.0, a message a line
//! (<https://agentclientprotocol.com/protocol/v1/overview>, schema v1.39.0).
//!
//! The official Rust crates are not used: `agent-client-protocol` 5.9.0 needs
//! `agent-client-protocol-schema`, and that one, since its 1.0, turns on `preserve_order` of
//! `serde_json`, which then holds for the whole program: the keys of every request to a model
//! would come in another order.
//!
//! The agent works with its own tools. It is offered none of this side's (files, terminals,
//! questions), and is given words only.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use ra_words::{Wording, say};
use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::process::{self, Family};
use crate::{CliAgent, CliAgents, Event, Events, Job, USUAL_FOLDER, Usage, asked, known};

/// The protocol's version this client speaks.
const VERSION: u64 = 1;
/// The protocol's error for an agent the user is not signed in to.
const NOT_SIGNED_IN: i64 = -32000;
/// How long a cancelled agent, or one whose input was closed, has to put its things in order
/// before it is killed.
const TO_LEAVE: Duration = Duration::from_secs(1);
/// How much of the end of what the agent wrote to its error output is told when it breaks off,
/// in characters.
const LAST_ERRORS: usize = 400;

/// Starts any command-line agent that speaks the Agent Client Protocol.
#[derive(Clone)]
pub struct Acp {
    /// How long an agent may take to answer that it is ready: a first start may fetch the
    /// program.
    pub start_timeout: Duration,
    /// The folder with what connects those the app knows (`connectors/`).
    connectors: Option<PathBuf>,
}

impl Acp {
    /// `connectors` is another folder than the app's own, which stands beside the running program.
    pub fn new(start_timeout: Duration, connectors: Option<PathBuf>) -> Self {
        Self {
            start_timeout,
            connectors: connectors.or_else(known::beside_the_app),
        }
    }

    /// What `agent` lacks on this computer, in words for the user, looked for in `path`, which
    /// [`process::login_path`] gave. Nothing of it is started.
    pub async fn lacks(&self, agent: &CliAgent, path: &str) -> Option<Wording> {
        let program = known::program(agent, self.connectors.as_deref(), path);
        program.await.err()
    }

    /// Starts `agent` once as for a job, and ends it when it is ready for one: whether it can be given
    /// work. An error says to the user why not.
    pub async fn tries(&self, agent: &CliAgent) -> Result<(), Wording> {
        // Where nothing of the user's is.
        let folder = std::env::temp_dir().display().to_string();
        let process = self.process(agent, &folder).await?;
        // Nobody says anything to it, and nobody hears of it.
        let (_orders, taken) = unbounded_channel();
        let mut started = Agent::new(process, taken, Vec::new(), Box::new(|_| ()));
        let mode = agent.works_in_mode();
        let ready = started.ready(&folder, mode, self.start_timeout).await;
        drop(started.close(false).await);
        match ready {
            Err(End::Failed(why)) => Err(why),
            Ok(_) | Err(End::Stopped) => Ok(()),
        }
    }

    async fn process(&self, agent: &CliAgent, folder: &str) -> Result<Child, Wording> {
        let path = process::login_path().await;
        let program = known::program(agent, self.connectors.as_deref(), &path).await?;
        Ok(program.start(folder, &path)?)
    }
}

impl CliAgents for Acp {
    fn start(&self, agent: &CliAgent, work: &str, events: Events) -> Box<dyn Job> {
        let (orders, taken) = unbounded_channel();
        tokio::spawn(run(
            self.clone(),
            agent.clone(),
            work.to_string(),
            taken,
            events,
        ));
        Box::new(Orders(orders))
    }
}

enum Order {
    Say(String),
    Answer(u64, bool),
    Cancel,
}

struct Orders(UnboundedSender<Order>);

// The job's end drops the other side: what is said to it after that is said to nobody.
impl Job for Orders {
    fn say(&self, text: &str) {
        let _ = self.0.send(Order::Say(text.to_string()));
    }

    fn answer(&self, request: u64, yes: bool) {
        let _ = self.0.send(Order::Answer(request, yes));
    }

    fn cancel(&self) {
        let _ = self.0.send(Order::Cancel);
    }
}

/// Why a job is over before its agent was through.
enum End {
    /// In words for the user and the model.
    Failed(Wording),
    Stopped,
}

async fn run(
    acp: Acp,
    agent: CliAgent,
    work: String,
    mut orders: UnboundedReceiver<Order>,
    events: Events,
) {
    let mut more = Vec::new();
    let folder = process::at_home(agent.works_in());
    if folder == process::at_home(USUAL_FOLDER) {
        // Where it cannot be made it is not there, which the start says.
        let _ = std::fs::create_dir_all(&folder);
    }
    let folder = folder.display().to_string();
    let started = tokio::select! {
        started = acp.process(&agent, &folder) => started.map_err(End::Failed),
        () = cancelled(&mut orders, &mut more) => Err(End::Stopped),
    };
    let process = match started {
        Ok(process) => process,
        Err(end) => return events(told(Err(end))),
    };
    let mode = agent.works_in_mode();
    let mut started = Agent::new(process, orders, more, events);
    let ended = match started.ready(&folder, mode, acp.start_timeout).await {
        Ok(()) => started.work(work).await,
        Err(end) => Err(end),
    };
    let events = started.close(matches!(ended, Err(End::Stopped))).await;
    events(told(ended));
}

fn told(ended: Result<String, End>) -> Event {
    match ended {
        Ok(words) => Event::Done(words),
        Err(End::Failed(why)) => Event::Failed(why.to_string()),
        Err(End::Stopped) => Event::Stopped,
    }
}

/// Returns when the job is cancelled; words that come for it before its agent is there are kept.
async fn cancelled(orders: &mut UnboundedReceiver<Order>, more: &mut Vec<String>) {
    while let Some(order) = orders.recv().await {
        match order {
            Order::Say(text) => more.push(text),
            Order::Cancel => return,
            Order::Answer(..) => unreachable!("nothing was asked yet"),
        }
    }
}

struct Agent {
    process: Child,
    id: u32,
    input: ChildStdin,
    output: Lines<BufReader<ChildStdout>>,
    errors: JoinHandle<String>,
    orders: UnboundedReceiver<Order>,
    events: Events,
    /// What it is told once its turn is over.
    more: Vec<String>,
    requests: u64,
    session: Option<String>,
    /// Its tool calls, each as described so far: a request for leave may name one by its id
    /// alone.
    tools: HashMap<String, Map<String, Value>>,
    /// What it asked leave for and has no answer to.
    asked: HashMap<u64, Asked>,
    asks: u64,
    /// The message it is writing, and its id where the agent gives one.
    message: String,
    message_id: Option<Value>,
    /// Its last whole message: the job's result, when nothing was written after it.
    last: String,
}

/// The agent's request for leave: its id, and the answers for this one time.
struct Asked {
    id: Value,
    yes: String,
    no: Option<String>,
}

impl Agent {
    fn new(
        mut process: Child,
        orders: UnboundedReceiver<Order>,
        more: Vec<String>,
        events: Events,
    ) -> Self {
        let input = process.stdin.take().expect("it is piped");
        let output = process.stdout.take().expect("it is piped");
        let errors = process.stderr.take().expect("it is piped");
        Self {
            id: process.id().expect("nobody has waited for it"),
            process,
            input,
            output: BufReader::new(output).lines(),
            errors: tokio::spawn(end_of(errors)),
            orders,
            events,
            more,
            requests: 0,
            session: None,
            tools: HashMap::new(),
            asked: HashMap::new(),
            asks: 0,
            message: String::new(),
            message_id: None,
            last: String::new(),
        }
    }

    /// Has it open a session in `folder`, in its `mode`.
    async fn ready(
        &mut self,
        folder: &str,
        mode: &str,
        start_timeout: Duration,
    ) -> Result<(), End> {
        let ready = Some(Instant::now() + start_timeout);
        let hello = json!({
            "protocolVersion": VERSION,
            "clientCapabilities": {},
            "clientInfo": {
                "name": "lighten",
                "title": "Lighten",
                "version": env!("CARGO_PKG_VERSION"),
            },
        });
        let hello = self.call("initialize", hello, ready).await?;
        if hello["protocolVersion"] != VERSION {
            let why = format!(
                "it speaks version {} of the Agent Client Protocol, and this app version {VERSION}",
                hello["protocolVersion"]
            );
            return Err(End::Failed(why.into()));
        }
        let session = json!({"cwd": folder, "mcpServers": []});
        let mut session = self.call("session/new", session, ready).await?;
        let Some(id) = session["sessionId"].as_str() else {
            return Err(End::Failed("it opened a session without an id".into()));
        };
        self.session = Some(id.to_string());
        self.mode(session["modes"].take(), mode, ready).await
    }

    /// The whole job, to its last words.
    async fn work(&mut self, work: String) -> Result<String, End> {
        let mut words = work;
        loop {
            let prompt = json!({
                "sessionId": self.session,
                "prompt": [{"type": "text", "text": words}],
            });
            let turn = self.call("session/prompt", prompt, None).await?;
            self.message_over();
            match turn["stopReason"].as_str() {
                Some("end_turn") if self.more.is_empty() => {
                    return Ok(std::mem::take(&mut self.last));
                }
                Some("end_turn") => words = std::mem::take(&mut self.more).join("\n"),
                reason => {
                    let reason = reason.unwrap_or("no reason given");
                    let mut why = format!("it stopped before the end ({reason})");
                    if !self.last.is_empty() {
                        why.push_str(&format!(". Its last words: {}", self.last));
                    }
                    return Err(End::Failed(why.into()));
                }
            }
        }
    }

    /// Puts the agent in the mode `wanted`, when one is, and tells which it works in; `modes` is
    /// what it said of them when it opened the session.
    async fn mode(
        &mut self,
        modes: Value,
        wanted: &str,
        ready: Option<Instant>,
    ) -> Result<(), End> {
        let known = modes["availableModes"].as_array();
        let known = known.map_or(&[][..], Vec::as_slice);
        let id = match wanted {
            "" => modes["currentModeId"].as_str().unwrap_or_default(),
            wanted => wanted,
        };
        let Some(mode) = known.iter().find(|mode| mode["id"] == id) else {
            if wanted.is_empty() {
                return Ok(());
            }
            let ids: Vec<&str> = known
                .iter()
                .filter_map(|mode| mode["id"].as_str())
                .collect();
            let why = match ids.is_empty() {
                true => format!("it has no modes, so it cannot be put in its mode `{wanted}`"),
                false => format!("it has no mode `{wanted}`; it has: {}", ids.join(", ")),
            };
            return Err(End::Failed(why.into()));
        };
        if !wanted.is_empty() {
            let set = json!({"sessionId": self.session, "modeId": wanted});
            self.call("session/set_mode", set, ready).await?;
        }
        let text = |field: &str| mode[field].as_str().unwrap_or_default().to_string();
        (self.events)(Event::Mode {
            name: text("name"),
            about: text("description"),
        });
        Ok(())
    }

    /// Sends a request and returns its result, and meanwhile takes what the agent sends and what
    /// the job is told.
    async fn call(
        &mut self,
        method: &str,
        params: Value,
        until: Option<Instant>,
    ) -> Result<Value, End> {
        self.requests += 1;
        let id = self.requests;
        self.send(json!({"id": id, "method": method, "params": params}))
            .await;
        loop {
            tokio::select! {
                line = self.output.next_line() => match line {
                    Ok(Some(line)) => {
                        if let Some(answer) = self.read(&line, id).await {
                            return answer.map_err(|error| End::Failed(refused(&error)));
                        }
                    }
                    Ok(None) => return Err(End::Failed(self.broke_off().await)),
                    Err(error) => {
                        let why = format!("reading its output failed: {error}");
                        return Err(End::Failed(why.into()));
                    }
                },
                order = self.orders.recv() => match order {
                    Some(Order::Say(text)) => self.more.push(text),
                    Some(Order::Answer(request, yes)) => self.answer(request, yes).await,
                    Some(Order::Cancel) | None => {
                        self.cancel(id).await;
                        return Err(End::Stopped);
                    }
                },
                () = tokio::time::sleep_until(until.unwrap_or_else(Instant::now)), if until.is_some() => {
                    return Err(End::Failed(say!("cli.no_answer", method = method)));
                }
            }
        }
    }

    /// Takes a line of the agent's; the result or the error of request `id` when it is its
    /// answer. What is no message of the protocol is passed over: some programs greet on their
    /// output.
    async fn read(&mut self, line: &str, id: u64) -> Option<Result<Value, Value>> {
        let mut message: Value = serde_json::from_str(line).ok()?;
        let params = message["params"].take();
        match (message["method"].as_str(), message.get("id")) {
            (Some("session/update"), None) => self.update(params),
            (Some("session/request_permission"), Some(id)) => {
                let id = id.clone();
                self.asks_leave(id, params).await;
            }
            // Something of this side's that it was not offered.
            (Some(method), Some(id)) => {
                let why = format!("this client has no `{method}`");
                let error = json!({"code": -32601, "message": why});
                self.send(json!({"id": id, "error": error})).await;
            }
            (None, Some(answered)) if *answered == id => {
                return Some(match message["error"].take() {
                    Value::Null => Ok(message["result"].take()),
                    error => Err(error),
                });
            }
            _ => {}
        }
        None
    }

    fn update(&mut self, mut params: Value) {
        let mut update = params["update"].take();
        match update["sessionUpdate"].as_str() {
            Some("agent_message_chunk") => {
                let id = update["messageId"].take();
                if self.message_id.as_ref().is_some_and(|last| *last != id) {
                    self.message_over();
                }
                self.message_id = Some(id);
                if let Some(text) = update["content"]["text"].as_str() {
                    self.message.push_str(text);
                }
            }
            Some("tool_call" | "tool_call_update") => {
                self.message_over();
                let Value::Object(call) = update else { return };
                if let Some(title) = self.describe(call).1 {
                    (self.events)(Event::Progress(title));
                }
            }
            Some("usage_update") => {
                let cost = &update["cost"];
                let cost = cost["amount"].as_f64().zip(cost["currency"].as_str());
                (self.events)(Event::Usage(Usage {
                    context_tokens: update["used"].as_u64().unwrap_or(0),
                    cost: cost.map(|(amount, unit)| (amount, unit.to_string())),
                }));
            }
            _ => {}
        }
    }

    /// The agent goes on to something else, or its turn is over: what it wrote is a whole
    /// message.
    fn message_over(&mut self) {
        self.message_id = None;
        let message = std::mem::take(&mut self.message);
        if !message.trim().is_empty() {
            self.last = message.trim().to_string();
            (self.events)(Event::Progress(self.last.clone()));
        }
    }

    /// Adds what the agent says of a tool call to what it said of it before; returns the whole,
    /// and its title when that is new.
    fn describe(&mut self, call: Map<String, Value>) -> (&Map<String, Value>, Option<String>) {
        let id = call.get("toolCallId").and_then(Value::as_str);
        let known = self.tools.entry(id.unwrap_or_default().into()).or_default();
        let before = known.get("title").cloned();
        known.extend(call.into_iter().filter(|(_, value)| !value.is_null()));
        let title = known
            .get("title")
            .filter(|title| before.as_ref() != Some(title));
        let title = title.and_then(Value::as_str).map(str::to_string);
        (known, title)
    }

    /// The agent asks leave for a tool call. Only a yes for this one time is the user's to give
    /// here: where the agent offers none, the answer is no.
    async fn asks_leave(&mut self, id: Value, mut params: Value) {
        let options = params["options"].take();
        let option = |kind: &str| {
            let options = options.as_array().into_iter().flatten();
            let option = options.into_iter().find(|option| option["kind"] == kind)?;
            option["optionId"].as_str().map(str::to_string)
        };
        let call = match params["toolCall"].take() {
            Value::Object(call) => call,
            _ => Map::new(),
        };
        let text = asked::text(self.describe(call).0);
        let no = option("reject_once");
        let Some(yes) = option("allow_once") else {
            self.reply(id, no).await;
            return (self.events)(Event::Progress(format!(
                "It asked for leave that holds from then on, which it does not get here. {text}"
            )));
        };
        self.asks += 1;
        self.asked.insert(self.asks, Asked { id, yes, no });
        (self.events)(Event::Asks {
            request: self.asks,
            text: text.into(),
            about: None,
        });
    }

    async fn answer(&mut self, request: u64, yes: bool) {
        if let Some(asked) = self.asked.remove(&request) {
            let option = if yes { Some(asked.yes) } else { asked.no };
            self.reply(asked.id, option).await;
        }
    }

    /// Answers a request for leave with this option of it; with none it does not get it either.
    async fn reply(&mut self, id: Value, option: Option<String>) {
        let outcome = match option {
            Some(option) => json!({"outcome": "selected", "optionId": option}),
            None => json!({"outcome": "cancelled"}),
        };
        self.send(json!({"id": id, "result": {"outcome": outcome}}))
            .await;
    }

    /// Tells the agent to stop its turn, the request `id`, and gives it a moment to.
    async fn cancel(&mut self, id: u64) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let asked: Vec<Asked> = self.asked.drain().map(|(_, asked)| asked).collect();
        for asked in asked {
            self.reply(asked.id, None).await;
        }
        let params = json!({"sessionId": session});
        self.send(json!({"method": "session/cancel", "params": params}))
            .await;
        let _ = tokio::time::timeout(TO_LEAVE, async {
            while let Ok(Some(line)) = self.output.next_line().await {
                let answer: Value = serde_json::from_str(&line).unwrap_or_default();
                if answer["id"] == id && answer["method"].is_null() {
                    return;
                }
            }
        })
        .await;
    }

    async fn send(&mut self, mut message: Value) {
        message["jsonrpc"] = json!("2.0");
        // An agent that has gone does not read: its closed output says so.
        let _ = self
            .input
            .write_all(format!("{message}\n").as_bytes())
            .await;
    }

    /// The agent closed its output in the middle of the job.
    async fn broke_off(&mut self) -> Wording {
        let how = match tokio::time::timeout(TO_LEAVE, self.process.wait()).await {
            Ok(Ok(status)) => status.to_string(),
            _ => "it closed its output".into(),
        };
        let errors = tokio::time::timeout(TO_LEAVE, &mut self.errors).await;
        let errors = errors.ok().and_then(Result::ok).unwrap_or_default();
        match errors.trim() {
            "" => say!("cli.broke_off", how = how),
            errors => say!("cli.broke_off_saying", how = how, errors = errors),
        }
    }

    /// Ends the agent's process and all it started. One that was not cancelled gets a moment to
    /// leave by itself once its input is closed; a cancelled one has had it.
    async fn close(mut self, cancelled: bool) -> Events {
        let family = Family::of(self.id).await;
        if !cancelled {
            drop(self.input);
            let _ = tokio::time::timeout(TO_LEAVE, self.process.wait()).await;
            // What it started on its way out.
            Family::of(self.id).await.kill();
        }
        family.kill();
        let _ = self.process.wait().await;
        self.events
    }
}

/// An error of the agent's, in words for the user and the model.
fn refused(error: &Value) -> Wording {
    if error["code"] == NOT_SIGNED_IN {
        return say!("cli.not_signed_in");
    }
    let mut said = error["message"].as_str().unwrap_or("an error").to_string();
    if !error["data"].is_null() {
        said.push_str(&format!(" ({})", error["data"]));
    }
    say!("cli.answered_error", said = said)
}

/// Reads the error output until it closes, and returns its last characters.
async fn end_of(mut errors: ChildStderr) -> String {
    let mut kept = Vec::new();
    let mut piece = [0; 4096];
    while let Ok(read @ 1..) = errors.read(&mut piece).await {
        kept.extend_from_slice(&piece[..read]);
        // Four bytes are the most a character takes.
        let over = kept.len().saturating_sub(4 * LAST_ERRORS);
        kept.drain(..over);
    }
    let text = String::from_utf8_lossy(&kept);
    let over = text.chars().count().saturating_sub(LAST_ERRORS);
    text.chars().skip(over).collect()
}
