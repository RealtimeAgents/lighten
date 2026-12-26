//! What is said between a client and the tools: the Model Context Protocol as its official Rust
//! SDK, `rmcp`, speaks it, over the lines the shell carries.

use std::borrow::Cow;
use std::convert::Infallible;
use std::sync::{Arc, LazyLock};

use ra_commands::{GRAMMAR, Where, goes};
use ra_core::cx::Work;
use ra_core::{BY_LABEL, computer};
use ra_protocol::{FrameId, Platform};
use rmcp::handler::server::common::schema_for_input;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ClientJsonRpcMessage, ErrorData,
    GetExtensions, Implementation, InitializeRequestParams, InitializeResult, JsonObject,
    JsonRpcMessage, ListToolsResult, MetaObject, PaginatedRequestParams, ProtocolVersion,
    ServerCapabilities, ServerConfig, ServerJsonRpcMessage, Tool, ToolAnnotations,
};
use rmcp::schemars::transform::RestrictFormats;
use rmcp::schemars::{self, JsonSchema};
use rmcp::service::{Peer, RequestContext, serve_directly};
use rmcp::transport::Transport;
use rmcp::{RoleServer, ServerHandler};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::{
    Content, NOT_THE_USER, act, follow, live, live_say, observe, run_task, stop, task_status,
    text_part,
};
use crate::{Inner, ShellCommand};

/// The capability, beside the protocol's own (`experimental`), of a client that a person types
/// into, such as the command in a terminal. It names the `processes` it runs in, the terminal's
/// among them. It is the client's word alone, and counts only while the user lets a terminal speak
/// for them ([`super::Mcp::terminal_answers`]).
pub(super) const PERSON: &str = "lighten/person";
/// The field of a result's `_meta` with the number of the task a `run_task` began.
const TASK: &str = "lighten/task";

/// Those only for a client the user types into.
static THEIRS: LazyLock<Vec<Tool>> = LazyLock::new(|| {
    vec![
        tool::<Nothing>("go_on", "The paused task goes on."),
        tool::<History>(
            "history",
            "The user's last tasks, newest first, as JSON, from the records on this computer. The `outcome` \
             of each is `done`, `failed`, `stopped`, `denied` (the user said no to what they were asked \
             last), `unanswered` (they did not answer it in time) or `running`.",
        ),
    ]
});

/// A client's connection, as its requests are answered.
struct Server {
    inner: Arc<Inner>,
    connection: u64,
    tools: Vec<Tool>,
}

/// A client's connection, as its lines come and go.
struct Lines {
    from: UnboundedReceiver<ClientJsonRpcMessage>,
    inner: Arc<Inner>,
    connection: u64,
}

/// Serves the client of `connection` until what is returned is dropped.
pub(super) fn serve(inner: &Arc<Inner>, connection: u64) -> UnboundedSender<ClientJsonRpcMessage> {
    let (messages, from) = unbounded_channel();
    let server = Server {
        inner: inner.clone(),
        connection,
        tools: tools(inner.platform),
    };
    let lines = Lines {
        from,
        inner: inner.clone(),
        connection,
    };
    inner.runtime.spawn(async move {
        // Directly: one that calls a tool before it said who it is gets its answer too.
        let running = serve_directly(server, lines, None);
        let _ = running.waiting().await;
    });
    messages
}

/// Reads a client's line; `work` is what there is by now. The error is for one that is no message
/// of the protocol ([`refuse`]).
pub(super) fn read(line: &str, work: Work) -> Result<ClientJsonRpcMessage, ErrorData> {
    let message = serde_json::from_str(line);
    let mut message: ClientJsonRpcMessage = message.map_err(|error| match error.is_data() {
        true => ErrorData::invalid_request("Invalid Request", None),
        false => ErrorData::parse_error("Parse error", None),
    })?;
    if let JsonRpcMessage::Request(request) = &mut message {
        request.request.extensions_mut().insert(work);
    }
    Ok(message)
}

pub(super) fn refuse(inner: &Inner, connection: u64, error: ErrorData) {
    send(inner, connection, &JsonRpcMessage::error(error, None));
}

fn send(inner: &Inner, connection: u64, message: &ServerJsonRpcMessage) {
    let line = serde_json::to_string(message).expect("a message is JSON");
    let state = inner.lock();
    inner.tell_shell(&state, ShellCommand::McpReply { connection, line });
}

impl Transport<RoleServer> for Lines {
    type Error = Infallible;

    fn send(
        &mut self,
        message: ServerJsonRpcMessage,
    ) -> impl Future<Output = Result<(), Infallible>> + Send + 'static {
        send(&self.inner, self.connection, &message);
        std::future::ready(Ok(()))
    }

    async fn receive(&mut self) -> Option<ClientJsonRpcMessage> {
        self.from.recv().await
    }

    async fn close(&mut self) -> Result<(), Infallible> {
        Ok(())
    }
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                ra_protocol::mcp::COMMAND,
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(format!(
                "Lighten operates this {}'s screen, mouse and keyboard. Hand its own \
                 agent a whole task with run_task and follow it with task_status, or act \
                 yourself: observe, then act with lines of its command language. The user \
                 sees who acts, answers questions before risky actions on the screen, and \
                 can take the mouse and keyboard back or stop you at any time.",
                computer(self.inner.platform).0
            ))
    }

    /// Those whose clients say who they are once, at the start (`initialize`): the user sees that
    /// name. A client that knows newer ones too is told these, and goes back to one of them.
    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        ProtocolVersion::known_up_to(&ProtocolVersion::LATEST_WITH_INITIALIZE).into()
    }

    async fn initialize(
        &self,
        mut request: InitializeRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<InitializeResult, ErrorData> {
        let answer = self.negotiate_initialize(&request)?;
        let person = request.capabilities.experimental.as_ref();
        let person = person.and_then(|others| others.get(PERSON)).map(|person| {
            let processes = person.get("processes").and_then(Value::as_array);
            let processes = processes.into_iter().flatten();
            processes.filter_map(Value::as_i64).collect()
        });
        let (who, version) = (&request.client_info, answer.protocol_version.as_str());
        super::connected(&self.inner, self.connection, who, version, person);
        // What it can do beside, such as ask its user, by the version agreed on and not the one it
        // came with: in a newer one a server asks in another way.
        request.protocol_version = answer.protocol_version.clone();
        context.peer.set_peer_info(request);
        Ok(answer)
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(
            self.tools().cloned().collect(),
        ))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let name = request.name.as_ref();
        let theirs = THEIRS.iter().any(|tool| tool.name == name);
        let claims = self.inner.lock().mcp.claims_a_person(self.connection);
        if theirs && claims && !self.tools().any(|tool| tool.name == name) {
            let why = format!("Not done: {NOT_THE_USER}.");
            return Ok(CallToolResult::error(vec![text_part(&why)]).into());
        }
        if !self.tools().any(|tool| tool.name == name) {
            let message = format!("Unknown tool: `{name}`");
            return Err(ErrorData::invalid_params(message, None));
        }
        let work: Work = *context.extensions.get().expect("`read` put it there");
        super::call_began(&self.inner, self.connection);
        let arguments = request.arguments.unwrap_or_default();
        let mut task = None;
        let content = self
            .tool(name, arguments, work, &context.peer, &mut task)
            .await;
        super::call_ended(&self.inner, self.connection);
        let mut result = match content {
            Ok(content) => CallToolResult::success(content),
            Err(text) => CallToolResult::error(vec![text_part(&text)]),
        };
        if let Some(task) = task {
            let mut meta = MetaObject::new();
            meta.insert(TASK.into(), json!(task));
            result = result.with_meta(Some(meta));
        }
        Ok(result.into())
    }
}

impl Server {
    /// The tools for this client.
    fn tools(&self) -> impl Iterator<Item = &Tool> {
        let typed = self.inner.lock().mcp.typed(self.connection);
        self.tools
            .iter()
            .chain(THEIRS.iter().filter(move |_| typed))
    }

    /// `work`: what there was when the client called. An act is void once it is another. `begun`
    /// gets the number of the task a call began.
    async fn tool(
        &self,
        name: &str,
        arguments: JsonObject,
        work: Work,
        peer: &Peer<RoleServer>,
        begun: &mut Option<u64>,
    ) -> Content {
        let (inner, connection) = (&self.inner, self.connection);
        match name {
            "observe" => {
                let Nothing {} = read_arguments(arguments)?;
                observe(inner, connection)
            }
            "act" => {
                let Act { frame_id, lines } = read_arguments(arguments)?;
                let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
                act(inner, connection, frame_id, &lines, work).await
            }
            "run_task" => {
                let RunTask { task, persistent } = read_arguments(arguments)?;
                if task.trim().is_empty() {
                    return Err("Bad arguments: task must be the task's text.".into());
                }
                let (id, text) = run_task(inner, connection, &task, persistent).await?;
                *begun = id;
                Ok(vec![text_part(&text)])
            }
            "task_steps" => {
                let TaskSteps {
                    task_id,
                    after,
                    wait_seconds,
                    ask_user,
                } = read_arguments(arguments)?;
                if wait_seconds < 0.0 {
                    return Err("Bad arguments: wait_seconds must be 0 or more.".into());
                }
                let asks = ask_user && !peer.supported_elicitation_modes().is_empty();
                let asks = asks.then_some(peer);
                let task_id = (task_id > 0).then_some(task_id);
                follow::task_steps(inner, connection, (task_id, after, wait_seconds), asks).await
            }
            "say" => {
                let Say { text } = read_arguments(arguments)?;
                if text.trim().is_empty() {
                    return Err("Bad arguments: text must be the words for the task.".into());
                }
                follow::say(inner, connection, &text).await
            }
            "status" => {
                let Nothing {} = read_arguments(arguments)?;
                follow::status(inner).await
            }
            "go_on" => {
                let Nothing {} = read_arguments(arguments)?;
                follow::go_on(inner)
            }
            "history" => {
                let History { limit } = read_arguments(arguments)?;
                super::history(inner, limit).await
            }
            "task_status" => {
                let TaskStatus {
                    task_id,
                    wait_seconds,
                } = read_arguments(arguments)?;
                if wait_seconds < 0.0 {
                    return Err("Bad arguments: wait_seconds must be 0 or more.".into());
                }
                task_status(inner, connection, task_id, wait_seconds).await
            }
            "live" => {
                let Live {
                    on,
                    microphone,
                    speaker,
                } = read_arguments(arguments)?;
                live(inner, connection, on, microphone, speaker).await
            }
            "live_say" => {
                let LiveSay { text } = read_arguments(arguments)?;
                if text.trim().is_empty() {
                    return Err("Bad arguments: text must be the user's words.".into());
                }
                live_say(inner, connection, &text).await
            }
            "stop" => {
                let Stop { task_id } = read_arguments(arguments)?;
                stop(inner, connection, (task_id != 0).then_some(task_id)).await
            }
            name => unreachable!("`{name}` is not among the tools"),
        }
    }
}

/// A tool's arguments; the error names the one that is wrong.
fn read_arguments<T: DeserializeOwned>(arguments: JsonObject) -> Result<T, String> {
    serde_path_to_error::deserialize(Value::Object(arguments))
        .map_err(|error| format!("Bad arguments: {error}."))
}

// Some models' APIs refuse a tool with an object without `properties`, or a number of a `format`
// that JSON Schema does not have.

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("properties" = {}))]
struct Nothing {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = RestrictFormats::default())]
struct Act {
    /// The frame of your last observe or act, whose pixels the points are.
    frame_id: FrameId,
    /// Command lines, one action or `say` or `confirm` each, run in order.
    lines: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RunTask {
    /// The task, as the user would type it.
    task: String,
    /// true: the task works on by itself until its goal is reached, with the longer limits of the
    /// app's Persistent switch. Only the user turns that on, in the app: while it is off, a task
    /// asked for so does not start.
    #[serde(default)]
    persistent: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = RestrictFormats::default())]
struct TaskSteps {
    /// Without it, or with 0, the newest task.
    #[serde(default)]
    #[schemars(range(min = 0))]
    task_id: u64,
    /// The number `n` of the last step you have: only later ones are given.
    #[serde(default)]
    #[schemars(range(min = 0))]
    after: u64,
    #[serde(default)]
    #[schemars(range(min = 0, max = 50))]
    wait_seconds: f64,
    /// true: when the task asks the user something, they are asked through you too (an
    /// elicitation), beside the screen.
    #[serde(default)]
    ask_user: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = RestrictFormats::default())]
struct Stop {
    /// The task to stop. Without it, or with 0, whatever runs.
    #[serde(default)]
    #[schemars(range(min = 0))]
    task_id: u64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Say {
    /// The words for the task.
    text: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = RestrictFormats::default())]
struct History {
    /// The most tasks to give.
    limit: usize,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = RestrictFormats::default())]
struct TaskStatus {
    #[schemars(range(min = 1))]
    task_id: u64,
    #[serde(default)]
    #[schemars(range(min = 0, max = 50))]
    wait_seconds: f64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Live {
    on: bool,
    /// false: Live takes nothing from the microphone.
    #[serde(default = "yes")]
    microphone: bool,
    /// false: Live's voice is not played; its words still show.
    #[serde(default = "yes")]
    speaker: bool,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LiveSay {
    /// The user's words.
    text: String,
}

fn tools(platform: Platform) -> Vec<Tool> {
    // The lines that mean something only inside the app's own loop are not offered, nor what goes
    // on about them on the lines below: `read` refuses them.
    let own = |line: &str| {
        let word = line.split_whitespace().next().unwrap_or_default();
        goes(word, Where::Client) == Some(false)
            || line.starts_with("  wait MS still ")
            || line.starts_with("  wait MS for ")
    };
    let mut left_out = false;
    let grammar: String = GRAMMAR
        .lines()
        .filter(|line| {
            left_out = match line.starts_with("   ") {
                true => left_out,
                false => own(line),
            };
            !left_out
        })
        .map(|line| format!("{line}\n"))
        .collect();
    let (this, more) = computer(platform);
    let act = format!(
        "Use this {this}'s mouse and keyboard yourself: lines of the app's command language, run in \
         order through the same checks as the app's own agent's actions. Points are pixels of the \
         picture of frame_id, the frame of your last observe or act; before each action the app \
         checks that the screen there has not changed since that frame, and refuses it if it \
         has. Every line is answered: sent, or not run and why. Whether an action did what it was \
         for is for you to see: after the last one the screen is let settle, and a new \
         observation (picture and text) follows, so you need not observe between acts.\n\
         Rules:\n\
         - After a line that changes the screen, write only lines that do not depend on the \
         change: they are checked against the new screen and refused where it changed.\n\
         - Point at a control by its number and name in the observation's list: click #12 \
         \"Pause\". It keeps the number from one observation to the next.\n\
         - Write X Y only for what the list does not have, and before the command, in brackets, \
         {BY_LABEL} As in: (Search button) click 494 213. To go on in another app, `open` it \
         first.\n\
         - Write `confirm TEXT` on the line before an action that sends something to other \
         people, pays, deletes for good or overwrites what cannot be restored: the user answers \
         on the screen. The app also asks the user by itself before a click on such a button.\n\
         - The user can take the mouse and keyboard back, or stop you, at any time; lines are \
         then refused until the user is done.\n\
         - One act takes at most 50 s.\n{more}\n{grammar}"
    );
    vec![
        tool::<Nothing>(
            "observe",
            "See the screen as the app's own agent sees it: the newest picture \
                            with its frame id and size, the app and window in front, and the front \
                            window's controls, numbered, with their positions. The picture's pixels are the \
                            points act takes. Each act answers with a new observation.",
        )
        .annotate(looks()),
        tool::<Act>("act", act),
        tool::<RunTask>(
            "run_task",
            "Hand a task to the app's own agent, as if the user had typed it into \
                            the app: the app's model, prompt, settings and budget do it, and the \
                            user sees it on the screen. Returns at once with the task's id; follow \
                            it with task_status. Refused while a task of the app's is under way, \
                            while another client acts, and after the user stopped agents.",
        ),
        tool::<TaskStatus>(
            "task_status",
            "How a task given with run_task stands: running, waiting for the user's \
                            answer to a question, stopped, done or failed; with what the app's \
                            agent said to the user, the time so far and the session's records \
                            file. A stopped task is over, and says what stopped it: the user took \
                            the mouse and keyboard or stopped it, or a client did; to go on, give \
                            a new task. Waits up to wait_seconds (at most 50) while the task is \
                             running, and answers at once, the question first, when the task asks \
                             something new.",
        )
        .annotate(looks()),
        tool::<TaskSteps>(
            "task_steps",
            "Follow a task of the app's agent step by step: the steps after the one \
                            numbered `after`, as JSON (what the agent does, says and asks, what \
                            became of each action, and the end). Answers at once when there are \
                            some, and else waits up to wait_seconds (at most 50) for one. `last` \
                            is the number to ask after next; `over` says that the task has ended. \
                            One that the user gave in the app is shown while it is under way.",
        ),
        tool::<Say>(
            "say",
            "Say something more to the task you gave with run_task while it is under \
                            way, or answer what its agent asked. A task the user gave in the app \
                            hears only the user. It answers no question about an action, and \
                            takes back no refusal of the user's: only the user does. Nor does it \
                            let a paused task go on: the words are kept until the user does.",
        ),
        tool::<Nothing>(
            "status",
            "How the app stands, as JSON: the task under way, whether Live and \
                            Persistent are on, whether the user stopped agents, and the client \
                            that acts.",
        )
        .annotate(looks()),
        tool::<Stop>(
            "stop",
            "Stop what is running: the app's task, which ends as stopped, or a \
                            client's actions, whose right to act is given back. Every key and button \
                            is let go of. With task_id, only that task, and nothing when another one \
                            runs by now. Unlike the user's own stop, it does not keep agents from \
                            acting afterwards.",
        ),
        tool::<Live>(
            "live",
            "Turn Live mode on or off, as its menu item does; the first time, the \
                            user is asked on the screen to agree, as from the menu. Live is the \
                            app's voice agent: it watches the screen, listens, talks and acts. For \
                            tests and automation: microphone false keeps the microphone out, so \
                            Live hears nothing and only live_say reaches it; speaker false keeps \
                            its voice from being played. Waits until Live listens or has failed, \
                            at most 50 s.",
        ),
        tool::<LiveSay>(
            "live_say",
            "Give Live words as if the user had said them: Live answers and acts \
                            exactly as after speech, and the user sees the words on the screen. \
                            Refused while Live is off. Returns at once; what Live says and does \
                            shows on the screen and in the session's records.",
        ),
    ]
}

/// Of a tool that changes nothing: Codex, for one, calls such a one without asking its user.
fn looks() -> ToolAnnotations {
    ToolAnnotations::new().read_only(true)
}

fn tool<T: JsonSchema + 'static>(
    name: &'static str,
    description: impl Into<Cow<'static, str>>,
) -> Tool {
    let arguments = schema_for_input::<T>().expect("arguments are an object");
    Tool::new(name, description, arguments)
}
