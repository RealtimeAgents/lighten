//! The gate and the core inside a shell's process.
//!
//! A shell written in another language links this as a library. It tells what happens on the machine
//! ([`ShellEvent`]) and does what it is told ([`ShellCommand`]); between the two are the action gate, the
//! core and its models. Both sides of the boundary are JSON, so a session needs two calls and no types of
//! ours ([`ffi`]).
//!
//! The session's clock is the shell's: it starts from the time the shell gives and runs on from
//! there, so the times the shell stamps on frames and input are on the same clock as the gate's.
//!
//! What it starts from, the configuration file, is `ra-settings`'.

mod browser;
pub mod ffi;
mod mcp;
pub mod messages;
mod pictures;
pub mod speech;

use std::collections::{BTreeSet, HashSet};
use std::fs::File;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine;
use bytes::Bytes;
use ra_cli_agent::CliAgents;
use ra_core::broke::Faults;
use ra_core::instant::{InstantCommand, stops};
use ra_core::{
    CaptureConfig, FromShell, Outside, Records, Setup, Step, SystemClock, WallClock, What,
};
use ra_gate::{Answer, FrameNote, Gate, Input, Outcome, Output, Posted, Settings};
use ra_model::Archive;
use ra_protocol::{
    AllowedApps, Capability, CoreMessage, Display, Frame, Front, Hello, Hotkey, HotkeyName,
    ImageEncoding, KeyPhase, LiveHeard, LiveInput, LivePhase, LiveSpeech, Micros, Party,
    Persistent, Platform, Progress, Question, QuestionAnswer, QuestionAnswered, Reason,
    ShellMessage, StatusCode, UserSpeech, UserText, ZoomResult,
};
use ra_settings::{AppConfig, keeps_python};
use ra_words::{Wording, say};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::sync::{Notify, oneshot};
use tokio::task::JoinHandle;

pub use crate::browser::{Browsers, use_browsers};
use crate::mcp::Mcp;
pub use crate::messages::{AnswerName, InputKind, OutcomeName, ShellCommand, ShellEvent};
use crate::pictures::Jpegs;
pub use ra_model::SecretStore;

/// How often the gate is told that time passed: the gap between actions and the screen's rest are
/// kept to this.
const TICK: Duration = Duration::from_millis(5);

fn no_records(at: &Path, error: &std::io::Error) -> Wording {
    let folder = at.display().to_string();
    say!("start.no_records", folder = folder, why = error.to_string())
}

pub type Sink = Box<dyn Fn(ShellCommand) + Send + Sync>;

/// A running session with its own threads. Dropping it stops it.
pub struct Embedded {
    inner: Arc<Inner>,
    runtime: Option<Runtime>,
    over: Option<oneshot::Receiver<()>>,
}

struct Inner {
    state: Mutex<State>,
    /// What panicked of the work for this session, on whatever thread ([`Inner::breaks`]).
    faults: Faults,
    /// Wakes [`from_core`] when something else did.
    broke: Notify,
    asked: Mutex<Asked>,
    budget: ra_core::Budget,
    works: ra_core::Works,
    sink: Sink,
    base_us: Micros,
    began: Instant,
    submissions: AtomicU64,
    /// Whether the core guesses at the words heard so far: only then are they passed on.
    speculates: bool,
    /// The configuration's own instant commands: a word of theirs may stop too.
    instant: Vec<InstantCommand>,
    read_only: bool,
    requires_proposal: bool,
    platform: Platform,
    /// What MCP clients ask the core.
    outside: UnboundedSender<Outside>,
    /// Where MCP clients' calls run.
    runtime: tokio::runtime::Handle,
    /// Wakes MCP clients' calls when what they wait for may have come: a receipt, a screen at
    /// rest, a change of holder, a new state of the core's.
    wake: Notify,
    /// The file the session's records go to, which no other session writes to.
    records_file: Option<PathBuf>,
    /// What the core writes, for the passwords an MCP client types.
    records: Records,
    /// How long the user has to answer a question before a client's action.
    confirm_timeout_ms: u32,
    /// Whether the display that is looked at is fixed, or follows the window.
    capture: CaptureConfig,
}

/// What the shell has from the session that is not over, as far as the shell was told: known also where
/// [`State`] is not to be used any more.
#[derive(Default)]
struct Asked {
    /// The action that was handed to the executor last. It ends by itself, and may have.
    action: Option<String>,
    /// The questions on the user's screen.
    questions: BTreeSet<String>,
    /// What was down when the executor reported last.
    held: Vec<String>,
}

/// The shell sees the screen no more.
struct Unseen {
    since: Micros,
    why: String,
    /// When it said that it sees it again. It has not shown it yet.
    back: Option<Micros>,
}

impl Unseen {
    /// Whether a frame ends it: one with a picture from after the loss, or, once the shell sees the
    /// screen again, one that says the screen is as it was, whose picture is not sent anew.
    fn is_over(&self, captured_us: Micros, picture: bool) -> bool {
        picture && captured_us >= self.since || self.back.is_some_and(|back| captured_us >= back)
    }
}

/// Everything behind one lock, so that commands leave in the order the gate decided them.
struct State {
    gate: Gate,
    /// `None` once the session is stopped: nothing is sent or delivered after.
    to_core: Option<UnboundedSender<FromShell>>,
    /// The frames' JPEGs, which the gate reads too.
    jpegs: Jpegs,
    mcp: Mcp,
    /// Live is on, by the core's last word of it ([`ShellCommand::LiveState`]).
    live_on: bool,
    /// How many words of Live's state the core has sent, and the last one's state and reason:
    /// what the MCP tool `live` waits for.
    live_states: u64,
    live_last: Option<(LivePhase, Option<Wording>)>,
    /// Live was turned on without the microphone: what the shell says it heard is not the user's.
    live_text_only: bool,
    /// Whether a task is persistent ([`ShellEvent::Persistent`]): a watching worker releases the
    /// right, but a human taking over still pauses the task.
    persistent: bool,
    // A new utterance can lift a spoken stop, never a physical stop or a budget cutoff.
    voice_stopped: bool,
    displays: Vec<Display>,
    unseen: Option<Unseen>,
    /// The display the window in front is on, as the core was told.
    front: Option<u32>,
    /// The core's own questions on the user's screen: their answers are not the gate's.
    questions: HashSet<String>,
}

impl State {
    /// Without `to_core` it is that of a session that is over.
    fn new(gate: Gate, to_core: Option<UnboundedSender<FromShell>>) -> Self {
        Self {
            gate,
            to_core,
            jpegs: Jpegs::default(),
            mcp: Mcp::default(),
            live_on: false,
            live_states: 0,
            live_last: None,
            live_text_only: false,
            persistent: false,
            voice_stopped: false,
            displays: Vec::new(),
            unseen: None,
            front: None,
            questions: HashSet::new(),
        }
    }

    fn stop_by_word(&mut self, now: Micros) -> Vec<Output> {
        if !self.gate.stopped() {
            self.voice_stopped = true;
        }
        self.gate.stop_key(now)
    }
}

impl Embedded {
    /// Starts a session from the app's configuration: the models its agents use (no other is
    /// made) read their keys from the environment, and its ChatGPT models sign in with what
    /// `secrets`, the shell's store, keeps; its records go to `records_dir`, and an agent that
    /// does not say how its model writes points or what it is shown gets what the model's own
    /// entry says, or else what is known of the model's family ([`ra_model::ModelConfig::with_profile`]).
    pub fn start(
        config: AppConfig,
        secrets: Option<Arc<dyn SecretStore>>,
        hello: Hello,
        now_us: Micros,
        sink: Sink,
    ) -> Result<Self, Wording> {
        Self::start_by(Arc::new(SystemClock), config, secrets, hello, now_us, sink)
    }

    /// [`Embedded::start`] where the time on the screen is not this machine's: `clock` says what
    /// the models are told instead.
    pub fn start_by(
        clock: Arc<dyn WallClock>,
        config: AppConfig,
        secrets: Option<Arc<dyn SecretStore>>,
        hello: Hello,
        now_us: Micros,
        sink: Sink,
    ) -> Result<Self, Wording> {
        let began = Instant::now();
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        // The records file is made here, under the first name no session has taken: two sessions
        // that start in the same second (a restart, two runs side by side) must not write into
        // one file. Whatever else the session keeps is named after it.
        let named = match &config.records_dir {
            None => None,
            Some(dir) => {
                let made = std::fs::create_dir_all(dir).and_then(|()| {
                    (1..)
                        .map(|n| match n {
                            1 => format!("session-{stamp}"),
                            n => format!("session-{stamp}-{n}"),
                        })
                        .find_map(|name| {
                            let log = dir.join(format!("{name}.jsonl"));
                            match File::options().write(true).create_new(true).open(&log) {
                                Ok(_) => Some(Ok((dir.join(name), log))),
                                Err(error) if error.kind() == ErrorKind::AlreadyExists => None,
                                Err(error) => Some(Err(error)),
                            }
                        })
                        .expect("some name is free")
                });
                Some(made.map_err(|error| no_records(dir, &error))?)
            }
        };
        let (keep_days, max_mb) = (config.records_keep_days, config.records_max_mb);
        let faults = Faults::default();
        let start = || {
            let from = (began, hello, now_us);
            Self::start_named(clock, config, secrets, named.as_ref(), from, sink, &faults)
        };
        let started = (faults.hears(start)).unwrap_or_else(|broke| Err(broke.words()));
        match (&started, named) {
            // The start does not wait for the disk.
            (Ok(_), Some((name, _))) => {
                std::thread::spawn(move || {
                    if let (Some(dir), Some(name)) = (name.parent(), name.file_name()) {
                        ra_core::tidy_records(dir, &name.to_string_lossy(), keep_days, max_mb);
                    }
                });
            }
            // A session that does not start leaves no records behind.
            (Err(_), Some((name, log))) => {
                let _ = std::fs::remove_file(log);
                let mut frames = name.into_os_string();
                frames.push("-frames");
                let _ = std::fs::remove_dir(PathBuf::from(frames));
            }
            (_, None) => {}
        }
        started
    }

    /// The rest of [`Embedded::start`], once the records file is made: `named` is the name the
    /// session's files take and the records file, `began` when the hello's `now_us` was true.
    fn start_named(
        clock: Arc<dyn WallClock>,
        config: AppConfig,
        secrets: Option<Arc<dyn SecretStore>>,
        named: Option<&(PathBuf, PathBuf)>,
        (began, hello, now_us): (Instant, Hello, Micros),
        sink: Sink,
        faults: &Faults,
    ) -> Result<Self, Wording> {
        let beside = |what: &str| {
            named.map(|(name, _)| {
                let mut beside = name.clone().into_os_string();
                beside.push(format!("-{what}"));
                PathBuf::from(beside)
            })
        };
        let records = match named {
            None => Records::none(),
            Some((_, log)) => {
                let frames = config.save_frames.then(|| beside("frames")).flatten();
                let records =
                    Records::file(log, frames).map_err(|error| no_records(log, &error))?;
                match config.save_policy_steps {
                    true => records.with_policy_steps(config.policy_steps_max_mb),
                    false => records,
                }
            }
        };
        let archive = config
            .save_requests
            .then(|| beside("requests"))
            .flatten()
            .map(|dir| Archive {
                dir,
                keep_images: false,
                passwords: records.passwords().clone(),
            });
        let names = config.session.team.as_ref();
        let folder = names.and_then(|names| names.folder.clone());
        let browser = browser::of(&config, folder.as_deref(), &secrets);
        let (mut setup, gate) = config.parts(secrets, archive, records)?;
        if let (Some(folder), Some((_, log))) = (folder, named) {
            let texts = log.with_file_name("python");
            keeps_python(&mut setup.config, &folder, &texts)
                .map_err(|error| no_records(&texts, &error))?;
        }
        setup.clock = clock;
        let log = named.map(|(_, log)| log.clone());
        let from = (began, hello, now_us);
        Self::anchored(from, setup, gate, sink, (log, browser), faults)
    }

    /// Starts a session from its parts.
    pub fn with(
        setup: Setup,
        gate: Settings,
        hello: Hello,
        now_us: Micros,
        sink: Sink,
    ) -> Result<Self, Wording> {
        let from = (Instant::now(), hello, now_us);
        let faults = Faults::default();
        let start = || Self::anchored(from, setup, gate, sink, (None, None), &faults);
        (faults.hears(start)).unwrap_or_else(|broke| Err(broke.words()))
    }

    /// `began` is when the caller's `now_us` was true: the start's own work (building models,
    /// opening files) must not set the session's clock behind the shell's. The hello the core
    /// gets says what the gate's settings say about pre-authorization, whatever the shell's said:
    /// the gate is the one that asks. `records_file` is where the setup's records go, `browser`
    /// what does jobs in one. This thread works for the session already.
    fn anchored(
        (began, mut hello, now_us): (Instant, Hello, Micros),
        setup: Setup,
        gate: Settings,
        sink: Sink,
        (records_file, browser): (Option<PathBuf>, Option<Arc<dyn CliAgents>>),
        faults: &Faults,
    ) -> Result<Self, Wording> {
        hello.pre_authorized = gate.pre_authorized;
        let faults = faults.clone();
        let of_the_session = faults.clone();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("ra-core")
            // For as long as the thread is there.
            .on_thread_start(move || std::mem::forget(of_the_session.here()))
            .enable_all()
            .build()
            .map_err(|error| say!("start.no_runtime", why = error.to_string()))?;
        let mut setup = setup;
        setup.config = setup.config.resolve()?;
        let read_only = setup.config.read_only();
        let requires_proposal = setup.config.requires_proposal();
        let speculates = setup.config.speculate.is_some();
        let instant = setup.config.instant.clone();
        let persistent = setup.config.persistent;
        let confirm_timeout_ms = setup.config.confirm_timeout_ms;
        let capture = setup.config.capture.clone();
        let records = setup.records.clone();
        setup.config.browser.on &= browser.is_some();
        let cli_agents = Arc::new(browser::Runners {
            commands: setup.config.cli_agents.starter(),
            browser,
        });
        let core = {
            let _in_runtime = runtime.enter();
            ra_core::start_with(setup, cli_agents)?
        };
        let mut gate = Gate::new(gate, hello.layout, hello.allowed_apps.clone(), now_us);
        if hello.capabilities.contains(&Capability::Judge) {
            gate.ask_the_shell_first();
        }
        gate.set_platform(hello.platform);
        let jpegs = Jpegs::default();
        gate.set_pictures(Box::new(jpegs.clone()));
        let inner = Arc::new(Inner {
            state: Mutex::new(State {
                jpegs,
                persistent,
                displays: hello.displays.clone(),
                ..State::new(gate, Some(core.to_core))
            }),
            faults,
            broke: Notify::new(),
            asked: Mutex::default(),
            budget: core.budget,
            works: core.works,
            sink,
            base_us: now_us,
            began,
            submissions: AtomicU64::new(0),
            speculates,
            instant,
            read_only,
            requires_proposal,
            platform: hello.platform,
            outside: core.outside,
            runtime: runtime.handle().clone(),
            wake: Notify::new(),
            records_file,
            records,
            confirm_timeout_ms,
            capture,
        });
        {
            let state = inner.lock();
            let holder = state.gate.holder();
            inner.tell_core(&state, ShellMessage::Hello(hello), Bytes::new());
            inner.tell_core(&state, ShellMessage::Holder(holder), Bytes::new());
        }
        let (ended, over) = oneshot::channel();
        let tells = runtime.spawn(from_core(
            inner.clone(),
            core.from_core,
            core.standing,
            core.finished,
            ended,
        ));
        runtime.spawn(steps(inner.clone(), core.progress));
        runtime.spawn(ticks(inner.clone(), tells));
        Ok(Self {
            inner,
            runtime: Some(runtime),
            over: Some(over),
        })
    }

    /// The file this session's records go to, one no other session writes to; `None` when the
    /// configuration keeps no records, and for a session started from its parts.
    pub fn records_file(&self) -> Option<&Path> {
        self.inner.records_file.as_deref()
    }

    /// The session's clock, in microseconds.
    pub fn now_us(&self) -> Micros {
        self.inner.now()
    }

    /// More words of `client`'s for the task `task`, which are not the user's ([`Outside::Say`]). What
    /// comes of them shows in the task's steps.
    pub fn client_says(&self, client: &str, task: u64, text: &str) {
        let (answer, _) = oneshot::channel();
        let _ = self.inner.outside.send(Outside::Say {
            client: client.into(),
            task,
            text: text.into(),
            answer,
        });
    }

    /// Something happened on the machine. `block` is a frame's JPEG; empty otherwise.
    pub fn event(&self, event: ShellEvent, block: Bytes) {
        let done = self.inner.faults.hears(|| match event {
            ShellEvent::McpLine { connection, line } => mcp::line(&self.inner, connection, &line),
            ShellEvent::McpClosed { connection } => {
                let mut state = self.inner.lock();
                mcp::closed(&self.inner, &mut state, connection);
            }
            event => self.inner.event(event, block),
        });
        if done.is_err() {
            // It is over when this returns, where it was the state that broke.
            drop(self.inner.lock());
        }
    }

    /// Who hears of what panics of the shell's own work for this session, which ends it too.
    pub fn faults(&self) -> &Faults {
        &self.inner.faults
    }

    /// Ends the session: its records are written out, and no command is delivered after this
    /// returns.
    pub fn stop(&mut self) {
        let Some(runtime) = self.runtime.take() else {
            return;
        };
        // What is at the executor is stopped and let go of first; then the core's input is
        // dropped, which ends its session and writes its records out.
        self.inner.end(None);
        if let Some(over) = self.over.take() {
            let _ = runtime
                .block_on(async { tokio::time::timeout(Duration::from_secs(3), over).await });
        }
        runtime.shutdown_timeout(Duration::from_millis(500));
    }
}

impl Drop for Embedded {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Inner {
    fn now(&self) -> Micros {
        self.base_us + self.began.elapsed().as_micros() as Micros
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        let mut state = self.state.lock().unwrap_or_else(|poisoned| {
            // Whoever panicked was changing it.
            let mut state = poisoned.into_inner();
            self.state.clear_poison();
            self.breaks(&mut state);
            state
        });
        // Check under the same lock as posts, confirmation answers and MCP.
        if self.budget.spent() && !state.gate.stopped() {
            let outputs = state.gate.stop_key(self.now());
            self.carry_out(&mut state, outputs);
        }
        state
    }

    /// The end, once, of a session of which something panicked ([`Faults`]). What is behind the lock may
    /// be half changed: it is thrown away unread, and the core's session ends as its input is gone. The
    /// shell stops the action it has, lets go of everything and is told why, as of any session that ends.
    fn breaks(&self, state: &mut State) {
        let now = self.now();
        let mut gate = Gate::new(Settings::default(), 0, AllowedApps::All {}, now);
        gate.stop_key(now);
        let before = std::mem::replace(state, State::new(gate, None));
        if before.to_core.is_none() {
            return;
        }
        let broke = self.faults.first().cloned().unwrap_or_default();
        self.records.broke(&broke, now);
        let Asked {
            action,
            questions,
            held,
        } = std::mem::take(&mut *self.asked());
        let abort = action.map(|action_id| ShellCommand::Abort { action_id });
        let hide = |action_id| ShellCommand::HideConfirm { action_id };
        let last = [ShellCommand::Release { keys: held }];
        let error = Some(broke.words());
        (abort.into_iter().chain(last))
            .chain(questions.into_iter().map(hide))
            .chain([ShellCommand::Ended { error }])
            .for_each(&self.sink);
        // An MCP client may wait for something of the session.
        self.wake.notify_waiters();
    }

    fn asked(&self) -> MutexGuard<'_, Asked> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends the session, once: the gate stops as on the stop key (the action at the executor is
    /// aborted, what is held is let go of, the queue is dropped), `last` is delivered, and
    /// nothing is delivered after it.
    fn end(&self, last: Option<ShellCommand>) {
        let mut state = self.lock();
        if state.to_core.is_none() {
            return;
        }
        let now = self.now();
        let outputs = state.gate.stop_key(now);
        self.carry_out(&mut state, outputs);
        for action_id in std::mem::take(&mut state.questions) {
            self.tell_shell(&state, ShellCommand::HideConfirm { action_id });
        }
        if let Some(last) = last {
            self.tell_shell(&state, last);
        }
        state.to_core = None;
    }

    fn tell_core(&self, state: &State, message: ShellMessage, block: Bytes) {
        if let Some(to_core) = &state.to_core {
            let _ = to_core.send(FromShell {
                message,
                block,
                sent_us: self.now(),
            });
        }
    }

    /// Tells the core what the gate has no part in: it has nothing to do then.
    fn pass_on(&self, state: &State, message: ShellMessage) -> Vec<Output> {
        self.tell_core(state, message, Bytes::new());
        Vec::new()
    }

    fn tell_shell(&self, state: &State, command: ShellCommand) {
        if state.to_core.is_none() {
            return;
        }
        match &command {
            ShellCommand::Post { action_id, .. } | ShellCommand::Judge { action_id, .. } => {
                self.asked().action = Some(action_id.clone());
            }
            ShellCommand::ShowConfirm { action_id: id, .. }
            | ShellCommand::ShowQuestion(Question {
                question_id: id, ..
            }) => {
                self.asked().questions.insert(id.clone());
            }
            ShellCommand::HideConfirm { action_id }
            | ShellCommand::EndConfirm { action_id, .. } => {
                self.asked().questions.remove(action_id);
            }
            ShellCommand::Release { .. } => self.asked().held.clear(),
            _ => {}
        }
        (self.sink)(command);
    }

    fn event(&self, event: ShellEvent, block: Bytes) {
        // Time is read with the lock held, so the gate never sees it go backwards.
        let mut state = self.lock();
        match &event {
            ShellEvent::Posted { held, .. } => self.asked().held.clone_from(held),
            ShellEvent::ConfirmAnswered { action_id, .. } => {
                self.asked().questions.remove(action_id);
            }
            _ => {}
        }
        let now = self.now();
        let outputs = match event {
            ShellEvent::Frame {
                frame_id,
                captured_us,
                geometry,
                changed,
                skipped,
                frontmost,
                pointer,
                elements,
                stages,
            } => {
                let shown = !block.is_empty();
                let again = |unseen: &mut Unseen| unseen.is_over(captured_us, shown);
                if state.unseen.take_if(again).is_some() {
                    state.gate.screen_seen(true);
                }
                state.jpegs.keep(frame_id, captured_us, block.clone());
                state.mcp.elements = elements.clone();
                let mut frame = Frame {
                    frame_id,
                    captured_us,
                    geometry,
                    changed,
                    skipped,
                    last_action: None,
                    frontmost,
                    pointer,
                    elements,
                    stages: stages.map(|stages| *stages),
                    encoding: ImageEncoding::Jpeg,
                };
                let note = FrameNote {
                    frame_id,
                    captured_us,
                    geometry,
                    changed: frame.changed.clone(),
                    frontmost: frame.frontmost.clone(),
                    // A table kept from an earlier picture is no evidence about this one.
                    elements: frame.fresh_elements().cloned(),
                };
                let (last_action, outputs) = state.gate.frame(note, now);
                frame.last_action = last_action;
                self.tell_core(&state, ShellMessage::Frame(frame), block);
                outputs
            }
            ShellEvent::Elements(read) => self.pass_on(&state, ShellMessage::Elements(read)),
            ShellEvent::Front { rect } => {
                let front = ra_protocol::display_of(&rect, &state.displays);
                if let Some(display) = front.filter(|_| front != state.front) {
                    state.front = front;
                    let follows = self.capture.fixed(&state.displays).is_none();
                    state.gate.front_on(front.filter(|_| follows));
                    self.tell_core(&state, ShellMessage::Front(Front { display }), Bytes::new());
                }
                Vec::new()
            }
            ShellEvent::Displays(now_there) => {
                state.displays = now_there.displays.clone();
                // It is said again of the displays there are now.
                state.front = None;
                state.gate.front_on(None);
                let outputs = state.gate.layout_changed(now_there.layout, now);
                self.tell_core(&state, ShellMessage::Displays(now_there), Bytes::new());
                outputs
            }
            ShellEvent::UserInput {
                kind: InputKind::Key,
            } if (state.mcp)
                .is_answer(state.gate.newest_frame().and_then(|f| f.frontmost.as_ref())) =>
            {
                Vec::new()
            }
            ShellEvent::UserInput { kind } => {
                let input = match kind {
                    InputKind::PointerMove => Input::PointerMove,
                    InputKind::Key | InputKind::OwnBox | InputKind::Other => Input::Other,
                };
                let own_box = kind == InputKind::OwnBox;
                // From an agent that holds the right to act the gate takes it, and its word of
                // that reaches the core. With none holding it the gate has nothing to say, and
                // Live, which holds the right only while an action of its own is on its way,
                // must still know that the user did something themselves. What they type into the
                // app's box may be an answer: that the core is told before the gate takes the right.
                if (state.live_on || state.persistent)
                    && kind != InputKind::PointerMove
                    && (own_box || !matches!(state.gate.holder().holder, Party::Agent { .. }))
                {
                    let input = LiveInput {
                        at_us: now,
                        own_box,
                    };
                    let told = ShellMessage::LiveInput(input);
                    self.tell_core(&state, told, Bytes::new());
                }
                state.gate.user_input(input, now)
            }
            ShellEvent::EscapeTwice {} => {
                state.voice_stopped = false;
                state.gate.escape_twice(now)
            }
            ShellEvent::StopButton {} => {
                state.voice_stopped = false;
                state.gate.stop_key(now)
            }
            ShellEvent::Hotkey { key, phase } => {
                let outputs = match (key, phase) {
                    (HotkeyName::Stop, KeyPhase::Down) => {
                        state.voice_stopped = false;
                        state.gate.stop_key(now)
                    }
                    (HotkeyName::Start, KeyPhase::Down) => {
                        state.gate.start_again();
                        Vec::new()
                    }
                    _ => Vec::new(),
                };
                // After the gate's own messages, so that the core hears of a stop before the key.
                self.carry_out(&mut state, outputs);
                let hotkey = Hotkey {
                    key,
                    phase,
                    at_us: now,
                };
                self.tell_core(&state, ShellMessage::Hotkey(hotkey), Bytes::new());
                Vec::new()
            }
            ShellEvent::ConfirmAnswered { action_id, answer }
                if state.questions.remove(&action_id) =>
            {
                let answered = QuestionAnswered {
                    question_id: action_id,
                    answer: match answer {
                        AnswerName::Yes | AnswerName::YesForTask => QuestionAnswer::Yes,
                        AnswerName::No => QuestionAnswer::No,
                        AnswerName::TimedOut => QuestionAnswer::TimedOut,
                    },
                };
                let answered = ShellMessage::QuestionAnswered(answered);
                self.tell_core(&state, answered, Bytes::new());
                Vec::new()
            }
            ShellEvent::ConfirmAnswered { action_id, answer } => {
                let answer = match answer {
                    AnswerName::Yes => Answer::Yes,
                    AnswerName::YesForTask => Answer::YesForTask,
                    AnswerName::No => Answer::No,
                    AnswerName::TimedOut => Answer::TimedOut,
                };
                state.gate.confirm_answered(&action_id, answer, now)
            }
            ShellEvent::QuestionFolder(chosen) => {
                self.pass_on(&state, ShellMessage::QuestionFolder(chosen))
            }
            ShellEvent::PauseAnswered(answered) => {
                // Continue is a word of the user's: the same target may be tried again.
                state.gate.user_spoke();
                self.pass_on(&state, ShellMessage::PauseAnswered(answered))
            }
            ShellEvent::PolicyAnswered(answered) => {
                self.pass_on(&state, ShellMessage::PolicyAnswered(answered))
            }
            ShellEvent::NeedsConfirm { confirm, sends } => match sends {
                Some(text) => state.gate.needs_confirm_to_send(confirm, text, now),
                None => state.gate.needs_confirm(confirm, now),
            },
            ShellEvent::NeedsPointer { why } => state.gate.needs_pointer(why, now),
            ShellEvent::Arrived { moved_us } => state.gate.arrived(moved_us, now),
            ShellEvent::Posted {
                start_us,
                end_us,
                outcome,
                detail,
                progress,
                held,
                way,
            } => {
                let outcome = match outcome {
                    OutcomeName::Done => Outcome::Done,
                    OutcomeName::Failed => Outcome::Failed {
                        detail: detail.unwrap_or_default(),
                    },
                    OutcomeName::Interrupted => {
                        let progress = progress.unwrap_or(Progress { done: 0, of: 0 });
                        match detail {
                            Some(detail) => Outcome::FocusMoved { progress, detail },
                            None => Outcome::Interrupted { progress },
                        }
                    }
                    OutcomeName::Refused => Outcome::Refused {
                        reason: Reason::Invalid,
                        detail: detail.unwrap_or_default(),
                    },
                    OutcomeName::NotAllowed => Outcome::Refused {
                        reason: Reason::AppNotAllowed,
                        detail: detail.unwrap_or_default(),
                    },
                    OutcomeName::NotAgreed => Outcome::Refused {
                        reason: Reason::NotAgreed,
                        detail: detail.unwrap_or_default(),
                    },
                    OutcomeName::Stale => Outcome::Refused {
                        reason: Reason::StaleTarget,
                        detail: detail.unwrap_or_default(),
                    },
                    OutcomeName::NoEffect => Outcome::NoEffect {
                        detail: detail.unwrap_or_default(),
                    },
                };
                let report = Posted {
                    start_us,
                    end_us,
                    outcome,
                    held,
                    way,
                };
                state.gate.posted(report, now)
            }
            ShellEvent::UserText { text } => self.typed(&mut state, text, None, now),
            ShellEvent::UtteranceStarted {} => {
                self.user_speech(&state, true);
                state.gate.utterance_started(now)
            }
            // Words of an utterance a stop or a takeover has voided would cost a guessed request for
            // nothing.
            ShellEvent::UserWords(words) if self.speculates && state.gate.talking() => {
                self.pass_on(&state, ShellMessage::UserWords(words))
            }
            ShellEvent::UserWords(_) => Vec::new(),
            ShellEvent::UtteranceEnded { text } => {
                let (counts, mut outputs) = state.gate.utterance_ended(text.is_some(), now);
                if let Some(text) = text.filter(|_| counts) {
                    if stops(&text, &self.instant) {
                        outputs.extend(state.stop_by_word(now));
                    }
                    self.user_text(&state, text, None);
                }
                // After the words: nothing may be begun between the two.
                self.user_speech(&state, false);
                outputs
            }
            ShellEvent::Status(status) => {
                if let Some(allowed_apps) = &status.allowed_apps {
                    state.gate.set_allowed_apps(allowed_apps.clone());
                }
                let outputs = match status.code {
                    StatusCode::InputMonitorFailed => state.gate.input_seen(false, now),
                    StatusCode::InputMonitorRecovered => state.gate.input_seen(true, now),
                    StatusCode::CaptureStopped => {
                        state.unseen = Some(Unseen {
                            since: now,
                            why: status.detail.clone().unwrap_or_default().into(),
                            back: None,
                        });
                        state.gate.screen_seen(false);
                        Vec::new()
                    }
                    StatusCode::CaptureResumed => {
                        if let Some(unseen) = &mut state.unseen {
                            unseen.back = Some(now);
                        }
                        Vec::new()
                    }
                    _ => Vec::new(),
                };
                self.tell_core(&state, ShellMessage::Status(status), Bytes::new());
                outputs
            }
            ShellEvent::OcrResult(read) => self.pass_on(&state, ShellMessage::OcrResult(read)),
            ShellEvent::OcrFailed(failed) => self.pass_on(&state, ShellMessage::OcrFailed(failed)),
            ShellEvent::ZoomResult { request_id, image } => {
                let result = ZoomResult {
                    request_id,
                    image,
                    encoding: ImageEncoding::Jpeg,
                };
                self.tell_core(&state, ShellMessage::ZoomResult(result), block);
                Vec::new()
            }
            ShellEvent::ZoomFailed(failed) => {
                self.pass_on(&state, ShellMessage::ZoomFailed(failed))
            }
            ShellEvent::Located(located) => self.pass_on(&state, ShellMessage::Located(located)),
            ShellEvent::LocateFailed(failed) => {
                self.pass_on(&state, ShellMessage::LocateFailed(failed))
            }
            ShellEvent::McpLine { .. } | ShellEvent::McpClosed { .. } => {
                unreachable!("the session takes an MCP client's events itself")
            }
            ShellEvent::LiveStart(start) => {
                state.live_text_only = start.text_only;
                self.pass_on(&state, ShellMessage::LiveStart(start))
            }
            ShellEvent::LiveStop(stop) => self.pass_on(&state, ShellMessage::LiveStop(stop)),
            ShellEvent::LiveMuted(mic) => self.pass_on(&state, ShellMessage::LiveMuted(mic)),
            ShellEvent::Persistent(switch) => {
                state.persistent = switch.on;
                self.pass_on(&state, ShellMessage::Persistent(switch))
            }
            ShellEvent::TerminalAnswers { on } => {
                state.mcp.terminal_answers = on;
                Vec::new()
            }
            ShellEvent::LiveMic(mic) => {
                self.tell_core(&state, ShellMessage::LiveMic(mic), block);
                Vec::new()
            }
            ShellEvent::LiveSpeech { speaking } => {
                if speaking && !state.live_text_only {
                    state.gate.user_spoke();
                }
                if speaking && !state.live_text_only && state.voice_stopped && !self.budget.spent()
                {
                    state.voice_stopped = false;
                    state.gate.start_again();
                }
                let speech = LiveSpeech {
                    speaking,
                    at_us: now,
                };
                self.tell_core(&state, ShellMessage::LiveSpeech(speech), Bytes::new());
                Vec::new()
            }
            ShellEvent::LiveHeard { text } => {
                let stop = !state.live_text_only && stops(&text, &self.instant);
                let heard = LiveHeard { text, at_us: now };
                self.tell_core(&state, ShellMessage::LiveHeard(heard), Bytes::new());
                if stop {
                    state.stop_by_word(now)
                } else {
                    Vec::new()
                }
            }
        };
        self.carry_out(&mut state, outputs);
    }

    /// The user typed `text`, for the task `task` alone where it was given for one.
    fn typed(
        &self,
        state: &mut State,
        text: String,
        task: Option<u64>,
        now: Micros,
    ) -> Vec<Output> {
        // The user typing a task is not a takeover, and after a stop it is the user starting
        // again.
        let outputs = if stops(&text, &self.instant) {
            state.stop_by_word(now)
        } else {
            state.gate.user_typed(now)
        };
        self.user_text(state, text, task);
        outputs
    }

    /// The user typed `text` for the task `task`, elsewhere than in the app.
    fn typed_for(&self, task: u64, text: String) {
        let mut state = self.lock();
        let now = self.now();
        let outputs = self.typed(&mut state, text, Some(task), now);
        self.carry_out(&mut state, outputs);
    }

    /// The user's words go to the core before the gate's outputs about them: the core must
    /// hear them before the epoch that voids what it sent until then.
    fn user_text(&self, state: &State, text: String, task: Option<u64>) {
        let submission = self.submissions.fetch_add(1, Ordering::Relaxed) + 1;
        let user = UserText {
            submission_id: format!("s{submission}"),
            text,
            task,
        };
        self.tell_core(state, ShellMessage::UserText(user), Bytes::new());
    }

    fn user_speech(&self, state: &State, speaking: bool) {
        let speech = UserSpeech { speaking };
        self.tell_core(state, ShellMessage::UserSpeech(speech), Bytes::new());
    }

    fn core_stands(&self, standing: ra_core::Standing) {
        let mut state = self.lock();
        // The core may not have let it be turned on.
        state.persistent = standing.persistent.on;
        state.mcp.followed.stands(&standing);
        self.wake.notify_waiters();
        self.tell_shell(&state, ShellCommand::Standing { standing });
    }

    fn core_message(&self, message: CoreMessage, block: Bytes) {
        let mut state = self.lock();
        let now = self.now();
        let outputs = match message {
            CoreMessage::Configure(configure) => {
                state.gate.configure(&configure);
                let capture = configure.capture;
                self.tell_shell(&state, ShellCommand::Configure { capture });
                Vec::new()
            }
            CoreMessage::HolderRequest(request) => state.gate.holder_request(request, now),
            CoreMessage::Act(_) if self.read_only => Vec::new(),
            CoreMessage::Act(act) => state.gate.act(act, now),
            CoreMessage::TypeMore(more) => state.gate.more(more, now),
            CoreMessage::Effect(effect) => {
                state.gate.effect(&effect);
                Vec::new()
            }
            CoreMessage::Cancel(cancel) => state.gate.cancel(cancel, now),
            // About no action, so the gate has no part in it: also where it is pre-authorized
            // the user is asked.
            CoreMessage::Question(question) => {
                state.questions.insert(question.question_id.clone());
                self.tell_shell(&state, ShellCommand::ShowQuestion(question));
                Vec::new()
            }
            CoreMessage::QuestionOver(over) => {
                if state.questions.remove(&over.question_id) {
                    let action_id = over.question_id;
                    self.tell_shell(&state, ShellCommand::HideConfirm { action_id });
                }
                Vec::new()
            }
            CoreMessage::Show(show) => {
                // A client may wait for a task to change.
                if show.state.is_some() || show.text.is_some() {
                    self.wake.notify_waiters();
                }
                self.tell_shell(&state, ShellCommand::Show { show });
                Vec::new()
            }
            CoreMessage::Perceive(perceive) => {
                self.tell_shell(&state, ShellCommand::Perceive(perceive));
                Vec::new()
            }
            CoreMessage::Ocr(ocr) => {
                self.tell_shell(&state, ShellCommand::Ocr(ocr));
                Vec::new()
            }
            CoreMessage::Zoom(zoom) => {
                self.tell_shell(&state, ShellCommand::Zoom(zoom));
                Vec::new()
            }
            CoreMessage::Locate(locate) => {
                self.tell_shell(&state, ShellCommand::Locate(locate));
                Vec::new()
            }
            // Live is between the shell and the core: the gate has no part in it but for the
            // Live agent's actions, which come as any agent's.
            CoreMessage::LiveState(live) => {
                state.live_on = !matches!(live.state, LivePhase::Off | LivePhase::Error);
                state.live_states += 1;
                state.live_last = Some((live.state, live.reason.clone()));
                // An MCP client may wait for Live to come on or go off.
                self.wake.notify_waiters();
                self.tell_shell(&state, ShellCommand::LiveState(live));
                Vec::new()
            }
            CoreMessage::LiveAudio(audio) => {
                let played = ShellCommand::LiveAudio {
                    rate: audio.rate,
                    channels: audio.channels,
                    pcm: base64::engine::general_purpose::STANDARD.encode(&block),
                };
                self.tell_shell(&state, played);
                Vec::new()
            }
            CoreMessage::LiveDrop(it) => {
                self.tell_shell(&state, ShellCommand::LiveDrop(it));
                Vec::new()
            }
            CoreMessage::LiveWords(words) => {
                self.tell_shell(&state, ShellCommand::LiveWords(words));
                Vec::new()
            }
            CoreMessage::LiveUsage(usage) => {
                self.tell_shell(&state, ShellCommand::LiveUsage(usage));
                Vec::new()
            }
            CoreMessage::LiveAction(action) => {
                self.tell_shell(&state, ShellCommand::LiveAction(action));
                Vec::new()
            }
            // The user speaks to Live while a task's agent works: its next action waits.
            CoreMessage::LiveHold(hold) => state.gate.hold(hold.on, now),
        };
        self.carry_out(&mut state, outputs);
    }

    /// Does what the gate decided, with the lock still held.
    fn carry_out(&self, state: &mut State, outputs: Vec<Output>) {
        for output in outputs {
            match output {
                Output::Send(message) => {
                    let (wake, driver) = state.mcp.seen(&message);
                    if let Some(driver) = driver {
                        self.tell_shell(state, driver);
                    }
                    if wake {
                        self.wake.notify_waiters();
                    }
                    self.tell_core(state, message, Bytes::new());
                }
                Output::Post(post) => self.tell_shell(
                    state,
                    ShellCommand::Post {
                        action_id: post.action_id,
                        action: post.action,
                        geometry: post.geometry,
                        background: post.background,
                        pointer: post.pointer,
                        borrow: post.borrow,
                        pid: post.pid,
                        window: post.window,
                        more: post.more,
                        not_on: post.not_on,
                    },
                ),
                Output::Judge {
                    action_id,
                    action,
                    geometry,
                    pid,
                    window,
                    confirm,
                } => {
                    let judge = ShellCommand::Judge {
                        action_id,
                        action,
                        geometry,
                        pid,
                        window,
                        confirm,
                    };
                    self.tell_shell(state, judge);
                }
                Output::TypeMore(more) => self.tell_shell(state, ShellCommand::TypeMore(more)),
                Output::ShowConfirm { action_id, confirm } => {
                    self.tell_shell(state, ShellCommand::ShowConfirm { action_id, confirm });
                }
                Output::Allow { action_id, text } => {
                    self.tell_shell(state, ShellCommand::Allow { action_id, text });
                }
                Output::HideConfirm { action_id } => {
                    self.tell_shell(state, ShellCommand::HideConfirm { action_id });
                }
                Output::Abort { action_id } => {
                    self.tell_shell(state, ShellCommand::Abort { action_id });
                }
                Output::Press { action_id } => {
                    self.tell_shell(state, ShellCommand::Press { action_id });
                }
                Output::Release { keys } => self.tell_shell(state, ShellCommand::Release { keys }),
            }
        }
    }
}

/// What the core sends goes through the gate; when the core is over, the shell is told.
async fn from_core(
    inner: Arc<Inner>,
    mut messages: UnboundedReceiver<ra_core::ToShell>,
    mut stands: UnboundedReceiver<ra_core::Standing>,
    finished: JoinHandle<Result<(), String>>,
    ended: oneshot::Sender<()>,
) {
    loop {
        tokio::select! {
            biased;
            message = messages.recv() => match message {
                Some(ra_core::ToShell { message, block }) => inner.core_message(message, block),
                None => break,
            },
            Some(standing) = stands.recv() => inner.core_stands(standing),
            () = inner.broke.notified() => break,
        }
    }
    // The core or something else: what the core had said before is told.
    if inner.faults.first().is_some() {
        inner.breaks(&mut inner.lock());
    }
    let error = match finished.await {
        Ok(Err(error)) => Some(error.into()),
        Ok(Ok(())) | Err(_) => None,
    };
    // A core that ended by itself: nothing it left queued may still be posted.
    inner.end(Some(ShellCommand::Ended { error }));
    let _ = ended.send(());
}

/// The steps of the core's tasks go to the shell as they come, until the session is over.
async fn steps(inner: Arc<Inner>, mut steps: UnboundedReceiver<ra_core::Progress>) {
    // The task towards a goal that is under way: what is done at once beside it ends nothing of it.
    let mut goal = None;
    while let Some(progress) = steps.recv().await {
        let turns_off = {
            let mut state = inner.lock();
            match progress.step {
                Step::Start {
                    what: What::Goal, ..
                } => {
                    goal = Some(progress.task);
                    state.gate.new_task();
                }
                Step::End { .. } if goal.is_none_or(|goal| goal == progress.task) => {
                    goal = None;
                    state.gate.task_over();
                }
                _ => {}
            }
            let turns_off = state.mcp.followed.step(&progress);
            inner.tell_shell(&state, ShellCommand::Progress { progress });
            turns_off
        };
        // A client may follow the task.
        inner.wake.notify_waiters();
        if turns_off {
            inner.event(
                ShellEvent::Persistent(Persistent { on: false }),
                Bytes::new(),
            );
        }
    }
}

/// `tells` is [`from_core`].
async fn ticks(inner: Arc<Inner>, tells: JoinHandle<()>) {
    let mut language = ra_words::language();
    let mut tick = || {
        let mut state = inner.lock();
        let now = inner.now();
        if state.to_core.is_none() {
            return false;
        }
        let outputs = state.gate.tick(now);
        inner.carry_out(&mut state, outputs);
        mcp::tick(&inner, &mut state, now);
        // What stands on the screen for long is said again in the language the user reads now.
        if std::mem::replace(&mut language, ra_words::language()) != ra_words::language()
            && let Some(standing) = state.mcp.followed.standing()
        {
            inner.tell_shell(&state, ShellCommand::Standing { standing });
        }
        true
    };
    loop {
        tokio::time::sleep(TICK).await;
        let goes_on = inner.faults.hears(&mut tick);
        if inner.faults.first().is_some() {
            break;
        }
        if goes_on != Ok(true) {
            return;
        }
    }
    // Something broke: that ends the session, unless it was that itself.
    inner.broke.notify_one();
    let _ = tells.await;
    inner.breaks(&mut inner.lock());
}
