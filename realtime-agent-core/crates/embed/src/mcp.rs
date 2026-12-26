//! An MCP server inside the session, for agents outside it such as Claude Code and Codex. A
//! client hands the app's own agent a task (`run_task`, `task_status`, `stop`), or acts itself
//! (`observe`, `act`) as an agent of the session, through the same gate as the app's own. For
//! tests and automation it turns Live mode on and off (`live`) and gives it words as the user's
//! (`live_say`), with the microphone out if it likes.
//!
//! The shell carries lines between a socket and here ([`crate::ShellEvent::McpLine`],
//! [`ShellCommand::McpReply`]): each is one JSON-RPC 2.0 message, as MCP's stdio transport has
//! them, and [`server`] reads and answers them. A connection is one client. Its agent holds the right to act from its first `act` until
//! it calls `stop`, goes away, makes no call for [`LAPSE_US`], or the user or a task of the app's
//! takes the right.

mod follow;
mod history;
mod server;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use bytes::Bytes;
use ra_commands::{Command, Pointed, Points, Space, Target, parse, split_description};
use ra_core::cx::Work;
use ra_core::instant::stops;
use ra_core::{
    Controls, Leave, Locate, NotPlaced, Numbers, Observation, Outside, StoppedBy, Taken, TaskPhase,
    TaskReport,
};
use ra_gate::{FrameNote, Output};
use ra_protocol::{
    Act, Action, Cancel, CancelTarget, Check, Confirm, ConfirmationState, Element, Elements,
    FrameId, Frontmost, HolderRequest, LivePhase, Means, Micros, Party, Reason, Receipt,
    ReceiptStatus, RefusedReason, Settled, ShellMessage, Show, ShowText,
};
use rmcp::model::{ClientJsonRpcMessage, ContentBlock, Implementation};
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::oneshot;
use tokio::time::Instant;

use crate::{Inner, ShellCommand, State};

/// The longest a call waits, under the 60 s that Codex gives a tool by default.
const LONGEST_WAIT: Duration = Duration::from_secs(50);
/// The core says that a task waits for the user a moment before the step with the question is here.
const STEP_COMES: Duration = Duration::from_secs(1);
/// Of an act's longest wait, how long it leaves for what it stops when its time runs out to
/// report.
const AFTER_STOP: Duration = Duration::from_secs(5);
/// A client's agent gives the right to act back after this long without a call of the client's:
/// Claude Code keeps its MCP servers connected for a whole conversation, which may have moved on.
const LAPSE_US: Micros = 120_000_000;
/// The right-to-act requests of clients are numbered from here, apart from the core's own.
const FIRST_REQUEST: u64 = 1 << 48;
/// A client's name is cut to this many characters on the screen and in the records.
const NAME_CHARS: usize = 40;
const UNNAMED: &str = "an MCP client";
const STOPPED: &str = "the user stopped agents, and none acts until the user lets them again (with the start key, \
     or a task typed in the app)";
const OUTLIVED: &str = "Nothing ran: after this act was called agents were stopped, or the user took over or said \
     something new. Observe again before you act, and only if it is still wanted.";
const OVER: &str = "The app's session is over.";
const NOT_THE_USER: &str = "that is the user's own to do in the app: \"Allow confirming in the terminal\" is off in \
     its Settings, under Advanced";
const LIVE_OFF: &str = "Live is off: turn it on with the live tool first ({\"on\": true}, and \
                        \"microphone\": false to keep the microphone out).";

/// The clients and what they have under way.
#[derive(Default)]
pub(crate) struct Mcp {
    clients: HashMap<u64, Client>,
    /// The actions of clients not answered yet.
    actions: HashMap<String, Tracked>,
    next_action: u64,
    next_reply: u64,
    next_request: u64,
    /// The connection whose client holds the right to act, as the shell was last told.
    driver: Option<u64>,
    /// The newest frame's controls, which the gate does not keep.
    pub(crate) elements: Option<Elements>,
    /// Whether the user lets a terminal speak for them ([`crate::ShellEvent::TerminalAnswers`]).
    /// What a client says of itself does not make it theirs: an agent too can type into a terminal,
    /// or say that a person does.
    pub(crate) terminal_answers: bool,
    /// The session's tasks, for a client that follows one.
    pub(crate) followed: follow::Followed,
}

struct Client {
    /// Where its messages are read ([`server::serve`]).
    messages: UnboundedSender<ClientJsonRpcMessage>,
    name: String,
    /// What the gate calls it.
    agent: String,
    /// The frame of its last observation, kept checkable for its next act.
    kept: Option<FrameId>,
    /// The app its last act left in front: a target nothing vouches for is acted on only there.
    working_in: Option<Frontmost>,
    /// The numbers of the front window's controls, as its observations gave them.
    numbers: Numbers,
    /// Its calls under way.
    calls: u32,
    /// When its last call ended, on the session's clock.
    last_us: Micros,
    /// Where a person types what it sends, by its own word alone ([`server::PERSON`]): the
    /// processes it runs in, the terminal's among them.
    person: Option<Vec<i64>>,
    /// Its user is asked a question there now, and the last that was put to them, by its number.
    asking: bool,
    put: Option<u64>,
    /// The last question of a running task that `task_status` answered at once for.
    told_of: Option<u64>,
    /// The last task it was told of.
    follows: Option<u64>,
}

/// What the gate said of a client's action.
#[derive(Default)]
struct Tracked {
    receipt: Option<Receipt>,
    settled: Option<Settled>,
    /// How the question before it went, once one was put or counted as answered.
    asked: Option<ConfirmationState>,
}

impl Mcp {
    fn name(&self, connection: u64) -> String {
        self.clients
            .get(&connection)
            .map_or_else(|| UNNAMED.into(), |client| client.name.clone())
    }

    /// Whether this client says that a person types into it.
    fn claims_a_person(&self, connection: u64) -> bool {
        let client = self.clients.get(&connection);
        client.is_some_and(|client| client.person.is_some())
    }

    /// Whether what this client sends counts as the user's own word.
    fn typed(&self, connection: u64) -> bool {
        self.terminal_answers && self.claims_a_person(connection)
    }

    /// Whether the words of this client go to `task`: a client gave it, or they are the user's.
    fn may_speak_to(&self, connection: u64, task: u64) -> bool {
        self.typed(connection) || self.followed.given.contains(&task)
    }

    /// Whether this client may be told of `task`: one that a client gave, the one under way, which is
    /// on the screen for whoever is let in to see, and one it was told of then, to its end. Whatever
    /// else the user did before is theirs, as `history` is.
    fn may_know(&mut self, connection: u64, task: u64, over: bool) -> bool {
        let may = !over || self.may_speak_to(connection, task);
        let Some(client) = self.clients.get_mut(&connection) else {
            return may;
        };
        if may {
            client.follows = Some(task);
        }
        client.follows == Some(task)
    }

    /// Whether a key pressed in the app `front` answers a question put to the user in a terminal: it goes
    /// to that terminal's own window. As with the answer on the screen, the user takes nothing
    /// back with it. The mouse answers nothing there.
    pub(crate) fn is_answer(&self, front: Option<&Frontmost>) -> bool {
        self.terminal_answers
            && front.is_some_and(|front| {
                self.clients.values().any(|client| {
                    let mut person = client.person.iter().flatten();
                    client.asking && person.any(|process| *process == front.pid)
                })
            })
    }

    /// Notes what the gate tells the core about clients' actions and the right to act. Returns
    /// whether a client's call may have something new to wait for, and what the shell should be
    /// told about who acts.
    pub(crate) fn seen(&mut self, message: &ShellMessage) -> (bool, Option<ShellCommand>) {
        match message {
            ShellMessage::Holder(holder) => {
                let driver = match &holder.holder {
                    Party::Agent { name } => self
                        .clients
                        .iter()
                        .find(|(_, client)| client.agent == *name)
                        .map(|(connection, _)| *connection),
                    Party::User {} | Party::Nobody {} => None,
                };
                let told = (driver != self.driver).then(|| ShellCommand::Driver {
                    name: driver.map(|connection| self.name(connection)),
                });
                self.driver = driver;
                (true, told)
            }
            ShellMessage::Receipt(receipt) => match self.actions.get_mut(&receipt.action_id) {
                Some(tracked) => {
                    tracked.receipt = Some(receipt.clone());
                    (true, None)
                }
                None => (false, None),
            },
            ShellMessage::Settled(settled) => match self.actions.get_mut(&settled.action_id) {
                Some(tracked) => {
                    tracked.settled = Some(settled.clone());
                    (true, None)
                }
                None => (false, None),
            },
            ShellMessage::Confirmation(confirmation) => {
                if let Some(tracked) = self.actions.get_mut(&confirmation.action_id) {
                    tracked.asked.get_or_insert(confirmation.state);
                }
                (false, None)
            }
            _ => (false, None),
        }
    }
}

/// A line from the client of `connection`.
pub(crate) fn line(inner: &Arc<Inner>, connection: u64, line: &str) {
    let read = {
        let mut state = inner.lock();
        let mcp = &mut state.mcp;
        server::read(line, inner.works.now()).map(|message| {
            let client = mcp.clients.entry(connection).or_insert_with(|| Client {
                messages: server::serve(inner, connection),
                name: UNNAMED.into(),
                agent: agent_name(UNNAMED, connection),
                kept: None,
                working_in: None,
                numbers: Numbers::default(),
                calls: 0,
                last_us: 0,
                person: None,
                asking: false,
                put: None,
                told_of: None,
                follows: None,
            });
            let _ = client.messages.send(message);
        })
    };
    if let Err(error) = read {
        server::refuse(inner, connection, error);
    }
}

/// The client of `connection` is gone: its frame is let go and its right to act given back.
pub(crate) fn closed(inner: &Inner, state: &mut State, connection: u64) {
    let driving = state.mcp.driver == Some(connection);
    let Some(client) = state.mcp.clients.remove(&connection) else {
        return;
    };
    if let Some(kept) = client.kept {
        state.gate.release_frame(kept);
        state.jpegs.let_go(kept);
    }
    if driving {
        give_back(inner, state);
    }
    record(
        inner,
        json!({"kind": "mcp", "event": "disconnect", "client": client.name}),
    );
}

/// Time passed: a client that holds the right to act and has made no call for [`LAPSE_US`] gives
/// it back.
pub(crate) fn tick(inner: &Inner, state: &mut State, now: Micros) {
    let lapsed = state
        .mcp
        .driver
        .and_then(|driver| state.mcp.clients.get(&driver))
        .is_some_and(|client| client.calls == 0 && now > client.last_us + LAPSE_US);
    if lapsed {
        give_back(inner, state);
    }
}

/// The client holding the right to act gives it back: what it has at the executor stops, its
/// queue is dropped, its keys are let go of.
fn give_back(inner: &Inner, state: &mut State) {
    state.mcp.next_request += 1;
    let request = HolderRequest {
        request_id: FIRST_REQUEST + state.mcp.next_request,
        agent: None,
    };
    let outputs = state.gate.holder_request(request, inner.now());
    inner.carry_out(state, outputs);
}

/// The client of `connection` said who it is and agreed on a version of the protocol.
fn connected(
    inner: &Inner,
    connection: u64,
    info: &Implementation,
    version: &str,
    person: Option<Vec<i64>>,
) {
    // Shown on the screen and kept in the records: one line, of a sensible length.
    let printed = info.name.chars().filter(|c| !c.is_control());
    let name: String = printed.take(NAME_CHARS).collect();
    let name = match name.trim() {
        "" => UNNAMED,
        name => name,
    };
    if let Some(client) = inner.lock().mcp.clients.get_mut(&connection) {
        client.agent = agent_name(name, connection);
        client.name = name.into();
        client.person = person;
    }
    record(
        inner,
        json!({
            "kind": "mcp",
            "event": "connect",
            "client": name,
            "client_version": info.version,
            "protocol": version,
        }),
    );
}

fn call_began(inner: &Inner, connection: u64) {
    if let Some(client) = inner.lock().mcp.clients.get_mut(&connection) {
        client.calls += 1;
    }
}

fn call_ended(inner: &Inner, connection: u64) {
    let mut state = inner.lock();
    let now = inner.now();
    if let Some(client) = state.mcp.clients.get_mut(&connection) {
        client.calls -= 1;
        client.last_us = now;
    }
}

/// The gate's name for the agent of a client: no agent of the app's configuration is called so.
fn agent_name(name: &str, connection: u64) -> String {
    format!("mcp:{name}#{connection}")
}

/// What a tool's call came to: its content, and whether it is an error.
type Content = Result<Vec<ContentBlock>, String>;

/// Why a client can do nothing for now: the app sees no picture of the screen.
fn unseen(state: &State) -> Option<String> {
    let why = &state.unseen.as_ref()?.why;
    Some(format!(
        "this app cannot see the screen: {why}. Try again once it is seen again; if it is locked, \
         only the user can unlock it."
    ))
}

fn observe(inner: &Inner, connection: u64) -> Content {
    let mut state = inner.lock();
    if let Some(why) = unseen(&state) {
        return Err(format!("No picture: {why}"));
    }
    look(&mut state, connection)
        .ok_or_else(|| "No picture of the screen has come yet: try again shortly.".into())
}

/// The newest frame as a client sees it, kept checkable for its next act in place of the one it
/// saw before. `None` before the first frame.
fn look(state: &mut State, connection: u64) -> Option<Vec<ContentBlock>> {
    let newest = state.gate.newest_frame()?.clone();
    let jpeg = state.jpegs.jpeg(newest.frame_id)?;
    // Not for a client that went away while its call ran: nobody would let the frame go.
    let client = state.mcp.clients.get_mut(&connection)?;
    if let Some(before) = client.kept.replace(newest.frame_id) {
        state.gate.release_frame(before);
        state.jpegs.let_go(before);
    }
    let front = newest.frontmost.as_ref();
    let table = state.mcp.elements.as_ref();
    // What it writes from here on it writes with what it is shown now.
    client.numbers.follow(window_of(front), table, false);
    let controls = Controls {
        numbered: table.map_or(&[], |_| client.numbers.known()),
        truncated: table.is_some_and(|table| table.truncated),
        near: None,
    };
    state.gate.keep_frame(newest.frame_id);
    state.jpegs.hold(newest.frame_id);
    let [width, height] = newest.geometry.image;
    let mut text = format!(
        "Frame {}: {width}x{height} pixels. Points in act are pixels of this picture: x 0 to \
         {width}, y 0 to {height}.\n",
        newest.frame_id
    );
    text.push_str(&ra_core::screen(
        front,
        controls,
        newest.geometry.image,
        Points::Pixels,
        Observation::ScreenshotA11yTree,
    ));
    let held = state.gate.held();
    if !held.is_empty() {
        text.push_str(&format!("Held down: {}.\n", held.join(" ")));
    }
    Some(vec![image_part(&jpeg), text_part(&text)])
}

/// The app's process and the window's number, by which a window is told from another.
fn window_of(front: Option<&Frontmost>) -> Option<(i64, u32)> {
    front.map(|app| (app.pid, app.window.as_ref().map_or(0, |window| window.id)))
}

/// One line of an act, as read.
enum Planned {
    Say(String),
    Confirm(String),
    /// With the question its target's place asks for, when only the pointing model found it, the
    /// frame that showed the target, when it is a newer one than the client's, the app whose
    /// control the target is ([`Act::target_pid`]), and that control.
    Action(
        Action,
        Option<String>,
        Option<FrameId>,
        Option<i64>,
        Option<Element>,
    ),
    /// An action at a control of the list, until the core has checked it.
    Numbered(Target, Pointed),
}

async fn act(
    inner: &Arc<Inner>,
    connection: u64,
    frame: FrameId,
    lines: &[&str],
    work: Work,
) -> Content {
    if let Some(task) = ask_core(inner, |answer| Outside::Task { task: None, answer }).await? {
        return Err(format!("Nothing ran: {}.", under_way(&task)));
    }
    let written: Vec<&str> = lines
        .iter()
        .flat_map(|line| line.lines())
        .filter(|line| !line.trim().is_empty())
        .collect();
    let (lines, space, note, working_in, numbers, then) = {
        let guard = inner.lock();
        let state = &*guard;
        if inner.read_only {
            return Err("Nothing ran: this session is read-only.".into());
        }
        if inner.requires_proposal {
            return Err("Nothing ran: this team requires reviewed actions. Use run_task.".into());
        }
        if inner.budget.spent() {
            return Err("Nothing ran: the session's budget is used up.".into());
        }
        if state.gate.stopped() {
            return Err(format!("Nothing ran: {STOPPED}."));
        }
        if let Some(why) = unseen(state) {
            return Err(format!("Nothing ran: {why}"));
        }
        if let Some(other) = state.mcp.driver.filter(|driver| *driver != connection) {
            return Err(format!(
                "Nothing ran: {} is acting through MCP, and one client acts at a time. Try again \
                 once it is done.",
                state.mcp.name(other)
            ));
        }
        let Some(basis) = state.gate.frame_note(frame) else {
            return Err(format!(
                "Nothing ran: frame {frame} is no longer kept: observe again."
            ));
        };
        let space = Space {
            points: Points::Pixels,
            image: basis.geometry.image,
            from: [0.0; 2],
        };
        let client = state.mcp.clients.get(&connection);
        // Its numbers stand for the controls where they are now.
        let mut numbers = client.map_or_else(Numbers::default, |client| client.numbers.clone());
        // Of a frame before the last it was shown, only the names say what its numbers meant.
        let newest_seen = client.is_some_and(|client| client.kept == Some(frame));
        let then = if newest_seen { numbers.now() } else { 0 };
        let newest = state.gate.newest_frame().unwrap_or(basis);
        let window = window_of(newest.frontmost.as_ref());
        numbers.follow(window, state.mcp.elements.as_ref(), true);
        for line in &written {
            if let Some(why) = numbers.no_text(line) {
                let what = "a text goes only into a control that takes one";
                return Err(refused(&written, line, &why, what));
            }
        }
        let lines: Vec<String> = written
            .iter()
            .flat_map(|line| numbers.lines_of(line))
            .collect();
        (
            lines,
            space,
            basis.clone(),
            client.and_then(|client| client.working_in.clone()),
            numbers,
            then,
        )
    };
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let plan = read(&lines, &space)?;
    let plan = locate(
        inner,
        &lines,
        plan,
        &note,
        working_in,
        (&numbers, then),
        (work, connection),
    )
    .await?;
    let (reply_id, plan, ids, acts, held, may) = {
        let mut guard = inner.lock();
        let state = &mut *guard;
        if state.gate.stopped() {
            return Err(format!("Nothing ran: {STOPPED}."));
        }
        // The client may have gone away while the core was asked about its task: its call
        // runs on, and must not act for it.
        let Some(client) = state.mcp.clients.get(&connection) else {
            return Err("Nothing ran: the client is gone.".into());
        };
        let agent = client.agent.clone();
        let holder = state.gate.holder().holder;
        // The app's own agent got the right since the core was asked (a task that began
        // meanwhile), or holds it with no task, for a command the user spoke: the right is
        // not taken from it.
        if matches!(&holder, Party::Agent { name } if *name != agent) {
            return Err(
                "Nothing ran: the app's own agent is acting. Wait until it is done, then \
                 observe again."
                    .into(),
            );
        }
        let holds = matches!(&holder, Party::Agent { name } if *name == agent);
        if !holds {
            state.mcp.next_request += 1;
            let request_id = FIRST_REQUEST + state.mcp.next_request;
            let request = HolderRequest {
                request_id,
                agent: Some(agent.clone()),
            };
            let outputs = state.gate.holder_request(request, inner.now());
            let refused = outputs.iter().find_map(|output| match output {
                Output::Send(ShellMessage::Refused(refused))
                    if refused.request_id == request_id =>
                {
                    Some(refused.reason)
                }
                _ => None,
            });
            inner.carry_out(state, outputs);
            match refused {
                Some(RefusedReason::UserActive) => {
                    return Err(
                        "Nothing ran: the user is using the computer. Wait until they \
                                stop, then observe again."
                            .into(),
                    );
                }
                Some(RefusedReason::Stopped) => return Err(format!("Nothing ran: {STOPPED}.")),
                None => {}
            }
        }

        state.mcp.next_reply += 1;
        let reply_id = format!("mcp-r{}", state.mcp.next_reply);
        let name = state.mcp.name(connection);
        let _ = inner.outside.send(Outside::RecordCommands {
            commands: lines.join("\n"),
            record: json!({"kind": "mcp", "event": "act", "client": name, "reply_id": reply_id, "frame_id": frame, "lines": lines}),
        });
        let epoch = state.gate.holder().epoch;
        let mut ids = Vec::new();
        let mut acts = Vec::new();
        let mut asking = None;
        let mut said = false;
        for (_, planned) in &plan {
            let id = match planned {
                Planned::Say(text) => {
                    let show = Show {
                        state: None,
                        text: Some(ShowText {
                            id: reply_id.clone(),
                            text: if said {
                                format!("\n{text}").into()
                            } else {
                                text.into()
                            },
                            append: said,
                        }),
                        cost_usd: None,
                    };
                    inner.tell_shell(state, ShellCommand::Show { show });
                    said = true;
                    None
                }
                Planned::Confirm(text) => {
                    asking = Some(text.clone());
                    None
                }
                Planned::Action(action, sight, newer, target_pid, control) => {
                    state.mcp.next_action += 1;
                    let action_id = format!("m{}", state.mcp.next_action);
                    state
                        .mcp
                        .actions
                        .insert(action_id.clone(), Tracked::default());
                    acts.push(Act {
                        action_id: action_id.clone(),
                        epoch,
                        agent: agent.clone(),
                        basis_frame: newer.unwrap_or(frame),
                        reply_id: Some(reply_id.clone()),
                        apart_from: None,
                        action: action.clone(),
                        check: Check::Auto {},
                        confirm: asking.take().or(sight.clone()).map(|text| Confirm {
                            text: text.into(),
                            timeout_ms: inner.confirm_timeout_ms,
                            about: None,
                            folder: None,
                        }),
                        guard: None,
                        target_pid: *target_pid,
                        control: control.clone(),
                        more: false,
                    });
                    Some(action_id)
                }
                Planned::Numbered(..) => unreachable!("`locate` made an action of it"),
            };
            ids.push(id);
        }
        // With the lock held: a client's stop is heard before it, or voids the epoch.
        let actions = acts.len() as u32;
        let may = asks_core(inner, |answer| Outside::MayGo {
            work,
            actions,
            answer,
        })?;
        (reply_id, plan, ids, acts, holds, may)
    };
    let actions: Vec<String> = ids.iter().flatten().cloned().collect();
    let may = answered(may).await?;
    let task = {
        let mut guard = inner.lock();
        let state = &mut *guard;
        let leave = match may {
            Leave::Go { task } => Ok(task),
            // Unless it took the right to act for this alone, it keeps it.
            Leave::Over => Err((!held, OUTLIVED.to_string())),
            Leave::TooMany { most } => {
                let why = format!(
                    "Nothing ran: the user lets you take at most {most} actions at a time, and with \
                     these it would be more. The mouse and the keyboard are given back. Observe \
                     again before you act."
                );
                Err((true, why))
            }
        };
        let task = match leave {
            Ok(task) => task,
            Err((gives_back, why)) => {
                for id in &actions {
                    state.mcp.actions.remove(id);
                }
                if gives_back && state.mcp.driver == Some(connection) {
                    give_back(inner, state);
                }
                return Err(why);
            }
        };
        for act in acts {
            let outputs = state.gate.act(act, inner.now());
            inner.carry_out(state, outputs);
        }
        task
    };

    let over = |state: &State| {
        actions.iter().all(|id| {
            state.mcp.actions[id]
                .receipt
                .as_ref()
                .is_some_and(|receipt| {
                    receipt.status != ReceiptStatus::Queued
                        && (receipt.status != ReceiptStatus::Applied
                            || state.mcp.actions[id].settled.is_some())
                })
        })
    };
    if !until(inner, Instant::now() + LONGEST_WAIT - AFTER_STOP, &over).await {
        {
            let mut guard = inner.lock();
            let state = &mut *guard;
            let cancel = Cancel {
                target: CancelTarget::Reply {
                    reply_id: reply_id.clone(),
                },
            };
            let outputs = state.gate.cancel(cancel, inner.now());
            inner.carry_out(state, outputs);
        }
        until(inner, Instant::now() + AFTER_STOP, &over).await;
    }

    let mut guard = inner.lock();
    let state = &mut *guard;
    let name = state.mcp.name(connection);
    let mut answer = String::new();
    let (mut acted, mut opened) = (false, false);
    for (k, ((line, planned), id)) in plan.iter().zip(&ids).enumerate() {
        let outcome = match (planned, id) {
            (Planned::Action(action, ..), Some(id)) => {
                let tracked = state
                    .mcp
                    .actions
                    .remove(id)
                    .expect("an action is tracked until its act answers");
                let receipt = tracked.receipt.as_ref();
                if receipt.is_some_and(|receipt| receipt.status == ReceiptStatus::Applied) {
                    acted |= !matches!(action, Action::Wait { .. });
                    opened |= matches!(action, Action::Open { .. });
                }
                if let Action::Type { text } = action {
                    let way = receipt.and_then(|receipt| receipt.way.as_ref());
                    let passwords = way.and_then(|way| way.passwords.as_deref());
                    inner.records.settled(text, passwords);
                }
                record(
                    inner,
                    action_record(&name, task, id, &reply_id, line, frame, &tracked),
                );
                outcome(&tracked, action, frame)
            }
            (Planned::Say(_), _) => "shown to the user".into(),
            (Planned::Confirm(_), _) => {
                // Its action comes next, and is still tracked.
                let next = ids.get(k + 1).and_then(Option::as_ref);
                let asked = next.and_then(|next| state.mcp.actions[next].asked);
                match asked {
                    Some(ConfirmationState::PreAuthorized) => {
                        "counted as allowed: the app is set to allow every action in advance".into()
                    }
                    Some(_) => "the user was asked".into(),
                    None => "the user was not asked: the next line did not reach its turn".into(),
                }
            }
            (Planned::Action(..), None) | (Planned::Numbered(..), _) => {
                unreachable!("every action was located and has an id")
            }
        };
        answer.push_str(&format!("{}. {line} -> {outcome}\n", k + 1));
    }
    let front = state.gate.newest_frame().and_then(|f| f.frontmost.clone());
    if let Some(client) = state.mcp.clients.get_mut(&connection).filter(|_| acted) {
        let still = |before: &Frontmost| front.as_ref().is_some_and(|now| now.pid == before.pid);
        // What it opened may come to the front only later: then it is the one in front next time.
        let coming = opened && note.frontmost.as_ref().is_some_and(still);
        client.working_in = front.filter(|_| !coming);
    }
    let mut content = vec![text_part(answer.trim_end())];
    content.extend(look(state, connection).unwrap_or_default());
    Ok(content)
}

/// Where each action of an act lands, by the flow the app's own agents' actions go through
/// ([`Outside::Locate`]): it goes where its target is found, and a target the pointing model
/// alone found asks the user first. When one is not found nothing runs, and the answer says why
/// for it. The numbers are as they are now, with the time the client's lines go by
/// ([`Numbers::now`]).
async fn locate<'a>(
    inner: &Inner,
    lines: &[&str],
    plan: Vec<(&'a str, Planned)>,
    note: &FrameNote,
    working_in: Option<Frontmost>,
    (numbers, then): (&Numbers, u64),
    (work, connection): (Work, u64),
) -> Result<Vec<(&'a str, Planned)>, String> {
    let client = inner.lock().mcp.name(connection);
    let mut placed = Vec::new();
    let mut asking = None;
    for (line, planned) in plan {
        let (action, numbered) = match planned {
            Planned::Action(action, ..) => (action, None),
            // Its point is set once the control is found.
            Planned::Numbered(target, act) => {
                let control = numbers.meant(target.number, then);
                (act.at([0.0, 0.0]), Some((target, control)))
            }
            other => {
                if let Planned::Confirm(question) = &other {
                    asking = Some(question.clone());
                }
                placed.push((line, other));
                continue;
            }
        };
        let confirm = asking.take();
        let asked = ask_core(inner, |answer| {
            Outside::Locate(Box::new(Locate {
                work,
                client: client.clone(),
                line: line.to_string(),
                action,
                numbered,
                confirm,
                frame: note.frame_id,
                geometry: note.geometry,
                frontmost: note.frontmost.clone(),
                elements: note.elements.clone(),
                working_in: working_in.clone(),
                answer,
            }))
        })
        .await?;
        let planned = match asked {
            Ok(placed) => Planned::Action(
                placed.action,
                placed.confirm,
                placed.frame,
                placed.pid,
                placed.control,
            ),
            Err(NotPlaced::Outlived) => return Err(OUTLIVED.into()),
            Err(NotPlaced::NotFound(why)) => {
                let what = "a line's target could not be told on the screen";
                return Err(refused(lines, line, &why, what));
            }
            Err(NotPlaced::Refused(why)) => {
                let what = "a check of this app's did not let a line go";
                return Err(refused(lines, line, &why, what));
            }
        };
        placed.push((line, planned));
    }
    Ok(placed)
}

/// What a client is told when none of its `lines` runs because of `line`; `what` is the reason in
/// a few words.
fn refused(lines: &[&str], line: &str, why: &str, what: &str) -> String {
    let mut answer = String::new();
    for (k, each) in lines.iter().enumerate() {
        let outcome = match *each == line {
            true => format!("refused: {why}"),
            false => "not run".to_string(),
        };
        answer.push_str(&format!("{}. {each} -> {outcome}\n", k + 1));
    }
    answer.push_str(&format!("Nothing ran: {what}."));
    answer
}

/// Reads an act's lines in the frame's space, each with what it is; a code fence is left out.
/// Every line must be one a client may write: when one is not, nothing runs, and the error says
/// why for each.
fn read<'a>(lines: &[&'a str], space: &Space) -> Result<Vec<(&'a str, Planned)>, String> {
    let mut plan = Vec::new();
    let mut wrong = Vec::new();
    for (k, line) in lines.iter().enumerate() {
        let planned = match parse(line, space) {
            Ok(Some(Command::Act(action))) => Ok(Planned::Action(action, None, None, None, None)),
            Ok(Some(Command::Numbered { target, act })) => Ok(Planned::Numbered(target, act)),
            Ok(Some(Command::Say(text))) => Ok(Planned::Say(text)),
            Ok(Some(Command::Confirm(text))) => {
                let next = lines.get(k + 1).map(|next| parse(next, space));
                if matches!(
                    next,
                    Some(Ok(Some(Command::Act(_) | Command::Numbered { .. })))
                ) {
                    Ok(Planned::Confirm(text))
                } else {
                    Err("`confirm` goes on the line right before the action it asks about".into())
                }
            }
            Ok(Some(Command::Done(_) | Command::Fail(_))) => Err(
                "`done` and `fail` belong to the app's own agent: your work ends when you say so, \
                 and run_task hands a task to the app's agent"
                    .to_string(),
            ),
            Ok(Some(Command::Ask(_))) => Err(
                "`ask` belongs to the app's own agent: ask your user in your own conversation"
                    .to_string(),
            ),
            Ok(Some(Command::Remember(_))) => Err(
                "`remember` belongs to the app's own agent: keep your notes yourself".to_string(),
            ),
            Ok(Some(Command::Note { .. } | Command::Handover(_))) => Err(
                "`note` and `handover` belong to the app's own agents, which you are not one of"
                    .to_string(),
            ),
            Ok(Some(Command::Policy(_))) => Err(
                "`policy` belongs to the app's own agent: act with the commands yourself"
                    .to_string(),
            ),
            Ok(Some(Command::Zoom(_))) => Err(
                "`zoom` belongs to the app's own agents: what this server shows is the screenshot"
                    .to_string(),
            ),
            Ok(Some(Command::Find(_))) => {
                Err("`find` belongs to the app's own agents: scroll and observe again".to_string())
            }
            Ok(Some(Command::Recent)) => Err(
                "`recent` belongs to the app's own agents: the screenshot after your lines is \
                 the screen as it is"
                    .to_string(),
            ),
            Ok(Some(Command::WaitUntil { .. })) => Err(
                "`wait MS still` and `wait MS for TEXT` belong to the app's own agents: write \
                 `wait MS`, then look at the screenshot after your lines"
                    .to_string(),
            ),
            Ok(None) => continue,
            Err(error) => Err(error.0),
        };
        match planned {
            Ok(planned) => plan.push((*line, planned)),
            Err(why) => wrong.push((k, why)),
        }
    }
    if wrong.is_empty() {
        return Ok(plan);
    }
    let mut answer = String::new();
    for (k, line) in lines.iter().enumerate() {
        let outcome = match wrong.iter().find(|(at, _)| *at == k) {
            Some((_, why)) => format!("refused: {why}"),
            None => "not run".to_string(),
        };
        answer.push_str(&format!("{}. {line} -> {outcome}\n", k + 1));
    }
    answer.push_str("Nothing ran: every line must be one this server takes.");
    Err(answer)
}

/// What became of a client's action, in words it can act on.
fn outcome(tracked: &Tracked, action: &Action, basis: FrameId) -> String {
    let Some(receipt) = &tracked.receipt else {
        return "no result yet".into();
    };
    let why = || why(receipt.reason, receipt.detail.as_deref(), basis);
    match receipt.status {
        ReceiptStatus::Queued => "no result yet: it was still waiting its turn".into(),
        // A wait does nothing that could fail.
        ReceiptStatus::Applied if matches!(action, Action::Wait { .. }) => "done".into(),
        ReceiptStatus::Applied => ra_core::outcome(
            receipt.status,
            None,
            None,
            None,
            Some(&receipt.times),
            tracked.settled.as_ref(),
            receipt.way.as_ref(),
        ),
        ReceiptStatus::Rejected | ReceiptStatus::Dropped | ReceiptStatus::Cancelled => {
            format!("not run: {}", why())
        }
        // As the core tells its own agents: the gate does it with input events next time.
        ReceiptStatus::Failed
            if receipt
                .way
                .as_ref()
                .is_some_and(|way| way.by == Means::Accessibility) =>
        {
            // Read back as having done nothing, it is safe to send again; one the app did
            // not answer in time may have been done.
            let first = if receipt.reason == Some(Reason::NoEffect) {
                ""
            } else {
                "it may have been done all the same: look at the new observation before you \
                 send it again; "
            };
            format!(
                "failed: {}; {first}the same line sent again next is done with the mouse or \
                 the keyboard instead",
                why()
            )
        }
        ReceiptStatus::Failed => format!("failed: {}", why()),
        ReceiptStatus::Interrupted => match receipt.progress {
            Some(progress) => format!(
                "stopped after {} of {} {}: {}",
                progress.done,
                progress.of,
                match action {
                    Action::Type { .. } => "characters",
                    _ => "steps",
                },
                why()
            ),
            None => format!("stopped part of the way: {}", why()),
        },
    }
}

fn why(reason: Option<Reason>, detail: Option<&str>, basis: FrameId) -> String {
    // The client's own user may answer it in a conversation that nobody here hears.
    let not_again = detail.map_or(String::new(), |told| {
        format!(
            " ({told}. They are heard where this app runs: as they type to it, or use the mouse \
             or the keyboard there)"
        )
    });
    let detail = detail.unwrap_or("no reason given");
    match reason {
        Some(Reason::StaleTarget) => {
            format!(
                "the screen changed there since frame {basis}: observe again, and where the target \
                 is still in its place send the same coordinates"
            )
        }
        Some(Reason::NotInFront) => {
            format!("what you opened was not in front ({detail}): observe again")
        }
        Some(Reason::FrameUnknown) => format!("frame {basis} is no longer kept: observe again"),
        Some(Reason::LayoutChanged) => {
            format!("the displays changed since frame {basis}: observe again")
        }
        Some(Reason::CaptureStalled) => {
            "no recent picture of the screen came to check it against: observe again".into()
        }
        Some(Reason::UserTakeover) => {
            "the user is using the computer: wait until they stop, then observe again".into()
        }
        Some(Reason::Stopped) => STOPPED.into(),
        Some(Reason::ConfirmDenied) => format!("the user said no{not_again}"),
        Some(Reason::ConfirmTimeout) => format!("the user did not answer in time{not_again}"),
        Some(Reason::NotAgreed) => {
            format!("the user was asked about it and has not said yes{not_again}")
        }
        Some(Reason::PriorRejected) => "an earlier line was not run".into(),
        Some(Reason::NotHolder) => "this client no longer held the right to act: a task of the \
                                    app's took it, or a stop gave it back"
            .into(),
        Some(Reason::AppNotAllowed) => {
            format!("the user does not allow acting on that app ({detail})")
        }
        Some(Reason::Invalid) => format!("the command is not valid ({detail})"),
        Some(Reason::InjectionFailed) => format!("the system refused the input ({detail})"),
        Some(Reason::CancelledByCore) => {
            "the act ran out of its 50 s: write fewer or shorter lines".into()
        }
        Some(Reason::UserTalking) => "the user started talking: observe again".into(),
        Some(Reason::UserSaid) => "the user said something new: observe again".into(),
        Some(Reason::Repeated) => "your last tries at this target had no effect: doing it again \
                                   does not help, so try another way or ask the user"
            .into(),
        Some(Reason::NoEffect) => format!("it had no effect ({detail})"),
        Some(Reason::UserUsingMouse) => format!(
            "the user is using the mouse, and this needs the pointer ({detail}): try it again in \
             a moment, or do it with keys or on a listed control"
        ),
        // A client's act carries no guard, so the guard's reasons do not come.
        Some(Reason::IdReused | Reason::EvidenceChanged | Reason::Expired) | None => detail.into(),
    }
}

/// A client's action in the records, as the core records an agent's, with the client's name.
fn action_record(
    client: &str,
    task: u64,
    id: &str,
    reply_id: &str,
    line: &str,
    frame: FrameId,
    tracked: &Tracked,
) -> Value {
    let receipt = tracked.receipt.as_ref();
    let times = receipt.map(|receipt| &receipt.times);
    let settled = tracked.settled.as_ref();
    json!({
        "kind": "mcp",
        "event": "action",
        "client": client,
        "task": task,
        "action_id": id,
        "reply_id": reply_id,
        "line": line,
        "description": split_description(line).0,
        "status": receipt.map(|receipt| receipt.status),
        "reason": receipt.and_then(|receipt| receipt.reason),
        "frame_id": frame,
        "received_shell_us": times.map(|times| times.received_us),
        "checked_shell_us": times.and_then(|times| times.checked_us),
        "inject_start_shell_us": times.and_then(|times| times.inject_start_us),
        "inject_end_shell_us": times.and_then(|times| times.inject_end_us),
        "first_change_shell_us": settled.and_then(|settled| settled.first_change_us),
        "settled_shell_us": settled.map(|settled| settled.settled_us),
        "settled_timed_out": settled.map(|settled| settled.timed_out),
    })
}

/// Hands the app's agent a task, with Persistent on for it when `persistent`. Its number goes with
/// the answer's words. How long a task may go on is the user's to say: no client raises that for
/// itself.
async fn run_task(
    inner: &Arc<Inner>,
    connection: u64,
    text: &str,
    persistent: bool,
) -> Result<(Option<u64>, String), String> {
    let client = {
        let mut state = inner.lock();
        if persistent && !state.persistent && !state.mcp.typed(connection) {
            return Err(
                "The task did not start: Persistent is off, and the user turns it on in the app, \
                 in its menu."
                    .into(),
            );
        }
        // The core gives the precise budget and reason when the cutoff is permanent.
        if state.gate.stopped() && !inner.budget.spent() {
            // One the user types lets agents act again, as in the app.
            if !state.mcp.typed(connection) {
                return Err(format!("The task did not start: {STOPPED}."));
            }
            state.voice_stopped = false;
            state.gate.start_again();
        }
        if let Some(why) = unseen(&state) {
            return Err(format!("The task did not start: {why}"));
        }
        if let Some(other) = state.mcp.driver.filter(|driver| *driver != connection) {
            return Err(format!(
                "The task did not start: {} is acting through MCP, and one client acts at a time.",
                state.mcp.name(other)
            ));
        }
        state.mcp.name(connection)
    };
    let text = text.to_string();
    let turned_on = persistent && follow::persistent_on(inner).await?;
    let taken = ask_core(inner, |answer| Outside::Text {
        client,
        text,
        answer,
    })
    .await?;
    let started = match taken {
        Taken::Started(task) => Some(task),
        _ => None,
    };
    if turned_on {
        follow::persistent_until_the_end_of(inner, started);
    }
    match taken {
        Taken::Started(task) => {
            inner.lock().mcp.followed.given.insert(task);
            let text = format!(
                "Task {task} started. Follow it with task_status and task_id {task}; stop ends it."
            );
            Ok((started, text))
        }
        Taken::UnderWay(task) => Err(format!(
            "The task did not start: one of this app's own tasks is under way (task {task}). Wait \
             for it with task_status, or end it with stop."
        )),
        Taken::Instant => Ok((
            None,
            "That is one of the app's instant commands: it ran at once, without a model, and no \
             task started."
                .into(),
        )),
        Taken::Refused(why) => Err(format!("The task did not start: {why}")),
    }
}

/// Answers once the task does not run, or asks something that this client has not been told of:
/// beside some questions it runs on.
async fn task_status(inner: &Arc<Inner>, connection: u64, task: u64, wait: f64) -> Content {
    let deadline = Instant::now() + Duration::from_secs_f64(wait.min(LONGEST_WAIT.as_secs_f64()));
    let step_comes = deadline.min(Instant::now() + STEP_COMES);
    loop {
        let woken = inner.wake.notified();
        tokio::pin!(woken);
        woken.as_mut().enable();
        let report = ask_core(inner, |answer| Outside::Task {
            task: Some(task),
            answer,
        })
        .await?
        .ok_or_else(|| no_task(task))?;
        let over = matches!(
            report.phase,
            TaskPhase::Done | TaskPhase::Failed | TaskPhase::Stopped(_)
        );
        let (open, news, answers) = {
            let mut state = inner.lock();
            if !state.mcp.may_know(connection, task, over) {
                return Err(not_told(task));
            }
            // That it is paused, its phase says.
            let open = state.mcp.followed.open.clone().filter(|open| {
                open.task == task && !matches!(open.question, follow::Question::GoesOn(_))
            });
            let number = open.as_ref().map(|open| open.number);
            let client = state.mcp.clients.get_mut(&connection);
            let news = client.is_some_and(|client| {
                number.is_some() && std::mem::replace(&mut client.told_of, number) != number
            });
            (open, news, state.mcp.may_speak_to(connection, task))
        };
        let until = match report.phase {
            TaskPhase::Running => deadline,
            TaskPhase::WaitingUser if open.is_none() => step_comes,
            _ => Instant::now(),
        };
        if news || Instant::now() >= until {
            let records = inner.records_file.as_deref();
            let text = status(&report, open.as_ref(), answers, records);
            return Ok(vec![text_part(&text)]);
        }
        let _ = tokio::time::timeout_at(until, woken).await;
    }
}

fn not_told(task: u64) -> String {
    format!(
        "The user gave task {task} in the app, and it is over: what they did is theirs to show. \
         \"Allow confirming in the terminal\" is off in its Settings, under Advanced."
    )
}

fn no_task(task: u64) -> String {
    format!("There is no task {task} that this app knows of: run_task gives the number.")
}

/// How a task stands, in words, what it asks first. `answers`: words of who reads this are the
/// answer to a question in words.
fn status(
    report: &TaskReport,
    open: Option<&follow::Open>,
    answers: bool,
    records: Option<&std::path::Path>,
) -> String {
    let id = report.id;
    let ended = report
        .ended_with
        .as_deref()
        .map_or(String::new(), |text| format!(": {text}"));
    let words = open.filter(|open| matches!(open.question, follow::Question::What));
    let mut text = match (report.phase, open) {
        (TaskPhase::Running | TaskPhase::WaitingUser, Some(open)) => {
            let (asks, by) = match (words, answers) {
                (Some(_), true) => ("asks", "Answer with say, or the user does in the app."),
                (Some(_), false) => ("asks", "Only the user answers it, in the app."),
                (None, _) => (
                    "asks the user on the screen",
                    "Only the user answers it, there.",
                ),
            };
            let meanwhile = match report.phase {
                TaskPhase::Running => "It runs on meanwhile.",
                _ => "It waits for the answer.",
            };
            format!("Task {id} {asks}: {}\n{by} {meanwhile}", open.text)
        }
        (TaskPhase::Running, _) => format!("Task {id} is running."),
        (TaskPhase::WaitingUser, _) => {
            format!("Task {id} is waiting for the user's answer to a question.")
        }
        (TaskPhase::Paused(by), _) => format!(
            "Task {id} is paused: {}. It goes on when the user says so, and ends if they do not \
             for some minutes.",
            by.in_words()
        ),
        (TaskPhase::Done, _) => format!("Task {id} is done{ended}"),
        (TaskPhase::Failed, _) => format!("Task {id} failed{ended}"),
        // The client's own stop names it. The others' text speaks to the user ("You took
        // over."): the client is told about the user.
        (TaskPhase::Stopped(StoppedBy::Client), _) => format!("Task {id} is stopped{ended}"),
        (TaskPhase::Stopped(by), _) => format!("Task {id} is stopped: {}.", by.in_words()),
    };
    text.push_str(&format!("\nThe task: {}", report.text));
    let said = report.said.iter();
    for said in said.filter(|said| words.is_none_or(|open| open.text != **said)) {
        text.push_str(&format!("\nThe agent said: {said}"));
    }
    let seconds = report.ms as f64 / 1000.0;
    match report.phase {
        TaskPhase::Done | TaskPhase::Failed | TaskPhase::Stopped(_) => text.push_str(&format!(
            "\nIt took {seconds:.1} s from its start to its end."
        )),
        _ => text.push_str(&format!("\n{seconds:.1} s since it began.")),
    }
    if let Some(records) = records {
        text.push_str(&format!("\nRecords: {}", records.display()));
    }
    text
}

/// The task under way, in words for a call it keeps from running.
fn under_way(task: &TaskReport) -> String {
    let state = match task.phase {
        TaskPhase::WaitingUser => "waiting for the user's answer",
        TaskPhase::Paused(_) => "paused until the user lets it go on",
        _ => "running",
    };
    format!(
        "one of this app's own tasks is under way (task {}, {state}). Wait for it with \
         task_status, or end it with stop",
        task.id
    )
}

/// Stops what is running, or `task` alone and only while it does.
async fn stop(inner: &Arc<Inner>, connection: u64, task: Option<u64>) -> Content {
    let (stopped, acting) = {
        let mut guard = inner.lock();
        let state = &mut *guard;
        let driver = state.mcp.driver.filter(|_| task.is_none());
        let acting = driver.map(|driver| state.mcp.name(driver));
        if acting.is_some() {
            give_back(inner, state);
        }
        // With the lock held, so that no act that was called before it goes to the core after it.
        let client = state.mcp.name(connection);
        let stopped = asks_core(inner, |answer| Outside::Stop {
            client,
            task,
            answer,
        })?;
        (stopped, acting)
    };
    let wanted = task;
    let task = answered(stopped).await?;
    let mut said = Vec::new();
    if let Some(name) = acting {
        said.push(format!(
            "Stopped {name}'s actions; its right to act is given back and every key and button is \
             let go of."
        ));
    }
    if let Some(task) = task {
        said.push(format!("Stopped task {task}."));
    }
    if said.is_empty() {
        said.push(match wanted {
            Some(task) => format!("Task {task} is not under way: nothing was stopped."),
            None => "Nothing was running.".into(),
        });
    }
    Ok(vec![text_part(&said.join(" "))])
}

/// Asks the shell to turn Live on or off, as its menu item does, and waits until it listens or
/// has failed, or is off.
async fn live(
    inner: &Arc<Inner>,
    connection: u64,
    on: bool,
    microphone: bool,
    speaker: bool,
) -> Content {
    let (client, before) = {
        let state = inner.lock();
        if state.live_on == on {
            return Ok(vec![text_part(match on {
                true => {
                    "Live is already on. To change its microphone or voice, turn it off and on \
                     again."
                }
                false => "Live is already off.",
            })]);
        }
        let switch = ShellCommand::LiveSwitch {
            on,
            microphone,
            speaker,
            by_client: !state.mcp.typed(connection),
        };
        inner.tell_shell(&state, switch);
        (state.mcp.name(connection), state.live_states)
    };
    record(
        inner,
        json!({"kind": "mcp", "event": "live", "client": client, "on": on,
               "microphone": microphone, "speaker": speaker}),
    );
    // Off and error both end Live; on is the first state past connecting.
    let over = |state: &State| {
        state.live_states > before
            && state.live_last.as_ref().is_some_and(|(phase, _)| {
                matches!(phase, LivePhase::Off | LivePhase::Error)
                    || (on && *phase != LivePhase::Connecting)
            })
    };
    let settled = until(inner, Instant::now() + LONGEST_WAIT, &over).await;
    let state = inner.lock();
    let last = state
        .live_last
        .clone()
        .filter(|_| state.live_states > before);
    match (on, settled, last) {
        (true, true, Some((LivePhase::Off | LivePhase::Error, reason))) => Err(format!(
            "Live did not come on: {}",
            reason.unwrap_or_else(|| "it went off.".into())
        )),
        (true, true, _) => {
            let mut text = "Live is on and listens".to_string();
            if !microphone {
                text.push_str(", with the microphone out: only live_say reaches it");
            }
            if !speaker {
                text.push_str("; its voice is not played");
            }
            text.push('.');
            Ok(vec![text_part(&text)])
        }
        (true, false, Some(_)) => Err(
            "Live is still connecting after 50 s: call live again to see whether it came on."
                .into(),
        ),
        (true, false, None) => Err(
            "Live has not come on within 50 s: the app may be asking the user on the screen to \
             agree to Live (it comes on with their yes), or it lacks the key of its model \
             (Settings, Models)."
                .into(),
        ),
        (false, true, _) => Ok(vec![text_part("Live is off.")]),
        (false, false, _) => Err("Live did not go off within 50 s.".into()),
    }
}

/// Gives Live `text` as the user's words.
async fn live_say(inner: &Arc<Inner>, connection: u64, text: &str) -> Content {
    let client = {
        let state = inner.lock();
        if !state.live_on {
            return Err(LIVE_OFF.into());
        }
        state.mcp.name(connection)
    };
    let words = text.to_string();
    ask_core(inner, |answer| Outside::LiveSay {
        client,
        text: words,
        answer,
    })
    .await?
    .map_err(|_| LIVE_OFF.to_string())?;
    {
        let mut guard = inner.lock();
        let state = &mut *guard;
        // As for words the shell heard: they may well ask for the same again, a new utterance lifts
        // a stop said before it, and a stop word stops at once.
        state.gate.user_spoke();
        if state.voice_stopped && !inner.budget.spent() {
            state.voice_stopped = false;
            state.gate.start_again();
        }
        if stops(text, &inner.instant) {
            let outputs = state.stop_by_word(inner.now());
            inner.carry_out(state, outputs);
        }
    }
    let mut said = "Live has the words as the user's. It answers and acts as after speech: what \
                    it says and does shows on the screen and in the session's records."
        .to_string();
    if let Some(records) = &inner.records_file {
        said.push_str(&format!("\nRecords: {}", records.display()));
    }
    Ok(vec![text_part(&said)])
}

/// The user's last tasks, as JSON.
async fn history(inner: &Arc<Inner>, most: usize) -> Content {
    let Some(now) = inner.records_file.clone() else {
        return Err("The configuration keeps no records, so there is no history.".into());
    };
    let folder = now.parent().expect("it is a file in a folder").to_owned();
    // The records may be many files.
    let read = move || history::last(&folder, &now, most);
    let tasks = tokio::task::spawn_blocking(read).await;
    let tasks = tasks.expect("reading the records does not panic");
    Ok(vec![text_part(&json!({"tasks": tasks}).to_string())])
}

/// Asks the core something and waits for its answer.
async fn ask_core<T>(
    inner: &Inner,
    asked: impl FnOnce(oneshot::Sender<T>) -> Outside,
) -> Result<T, String> {
    answered(asks_core(inner, asked)?).await
}

/// Asks the core something, which hears it after all it was asked and told before.
fn asks_core<T>(
    inner: &Inner,
    asked: impl FnOnce(oneshot::Sender<T>) -> Outside,
) -> Result<oneshot::Receiver<T>, String> {
    let (answer, answered) = oneshot::channel();
    match inner.outside.send(asked(answer)) {
        Ok(()) => Ok(answered),
        Err(_) => Err(OVER.into()),
    }
}

async fn answered<T>(asked: oneshot::Receiver<T>) -> Result<T, String> {
    asked.await.map_err(|_| OVER.into())
}

/// Waits until `over` holds, or until `deadline`; returns whether it holds.
async fn until(inner: &Inner, deadline: Instant, over: &impl Fn(&State) -> bool) -> bool {
    loop {
        let woken = inner.wake.notified();
        tokio::pin!(woken);
        woken.as_mut().enable();
        if over(&inner.lock()) {
            return true;
        }
        if tokio::time::timeout_at(deadline, woken).await.is_err() {
            return over(&inner.lock());
        }
    }
}

fn record(inner: &Inner, value: Value) {
    let _ = inner.outside.send(Outside::Record(value));
}

fn text_part(text: &str) -> ContentBlock {
    ContentBlock::text(text)
}

fn image_part(jpeg: &Bytes) -> ContentBlock {
    ContentBlock::image(BASE64.encode(jpeg), "image/jpeg")
}
