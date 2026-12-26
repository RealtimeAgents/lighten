//! The part that decides.
//!
//! The core talks to one shell through the protocol's messages and to models through
//! [`ra_model::Model`]. It runs a task with one or more agents, asks the shell for the right to
//! act, turns a model's lines into actions as they arrive, and records what happened. It never
//! touches the machine and never enforces the action gate: the shell does, and the core learns
//! the outcome from receipts.

pub mod ability;
pub mod broke;
pub mod checks;
pub mod classes;
mod config;
pub mod control_words;
pub mod cx;
pub mod goals;
pub mod hand;
pub mod instant;
mod lacks;
pub mod live;
mod locate;
pub mod look;
mod marks;
pub mod member;
pub mod memory;
pub mod now;
mod numbers;
pub mod page;
pub mod past;
pub mod policies;
mod progress;
mod prompt;
mod reading;
mod records;
pub mod retry;
pub mod round;
mod session;
mod sheet;
mod stronger;
pub mod study;
mod which;

pub use ability::{AskConfig, Spent, Sums};
pub use config::{
    AgentConfig, BrowserConfig, BudgetFor, CaptureConfig, CheckWhen, CliAgentsConfig, Config,
    DoneCheckConfig, EarlierTasksConfig, HedgeConfig, Limits, LiveConfig, MemoryConfig,
    PointerConfig, PolicyConfig, RouteConfig, SettleConfig, SpeculateConfig, StuckConfig,
    TaskLimits, WaitStillConfig, Wake,
};
pub use numbers::{Meant, Numbered, Numbers};
pub use progress::{
    CutReason, JobState, MemoryEvent, Phase, PolicyEvent, PolicyWord, Progress, RequestKind,
    RightMoved, Step, WatchEvent, What,
};
pub use prompt::{BY_LABEL, Controls, computer, ordinary, outcome, screen};
pub use ra_model::{Observation, PointsConfig, Thresholds};
/// The check of the process policies' JavaScript runs in, for a shell's self-test.
pub use ra_policy::selftest::run as policy_selftest;
pub use ra_policy::{share, shelf};
pub use records::{
    Records, forget_task, forget_tasks, give_task, is_being_written, task_records, tidy_records,
    write_table,
};
pub use session::{AtLimit, Leave, Standing, SwitchStands, Talk, UnderWay, Which};

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::SystemTime;

use bytes::Bytes;
use cx::Work;
use hand::Parts;
use ra_cli_agent::CliAgents;
use ra_model::Model;
use ra_protocol::{CoreMessage, Micros, ShellMessage};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// A message from the shell, out of its envelope.
#[derive(Debug, Clone, PartialEq)]
pub struct FromShell {
    pub message: ShellMessage,
    /// A frame's image or a piece of audio; empty for other messages.
    pub block: Bytes,
    /// The envelope's `sent_us`.
    pub sent_us: Micros,
}

/// A message for the shell, to be put in an envelope.
#[derive(Debug, Clone, PartialEq)]
pub struct ToShell {
    pub message: CoreMessage,
    /// Live's voice for a `live.audio`; empty for other messages.
    pub block: Bytes,
}

/// The date and time the user's clock shows, for the model.
pub trait WallClock: Send + Sync {
    /// For example `2026-12-16 10:02, Wednesday`.
    fn local(&self) -> String;

    /// The time to tell how long ago something was, over a sleep of the machine too.
    fn now(&self) -> SystemTime {
        SystemTime::now()
    }
}

/// The machine's clock.
pub struct SystemClock;

impl WallClock for SystemClock {
    fn local(&self) -> String {
        jiff::ZonedDateTime::now()
            .strftime("%Y-%m-%d %H:%M, %A")
            .to_string()
    }
}

pub struct Setup {
    pub config: Config,
    /// The models, by the names agents use for them.
    pub models: HashMap<String, Arc<dyn Model>>,
    pub records: Records,
    pub clock: Arc<dyn WallClock>,
}

/// What the embedder asks of the core for a client outside the shell, such as an MCP client
/// (`ra-embed`). The shell's protocol carries none of it: the client is not the user, and the
/// shell's messages are the user's and the machine's.
#[derive(Debug)]
pub enum Outside {
    /// Take `text` as if the user had typed it, on behalf of `client`, unless a task is under
    /// way: words of a client never steer or answer the user's task. The answer says what came of
    /// it. The records say whose it was.
    Text {
        client: String,
        text: String,
        answer: oneshot::Sender<Taken>,
    },
    /// How a task stands, or with `None` the task under way; the answer is `None` for a task the
    /// core does not know (never begun, or ended 16 tasks ago), or when none is under way.
    Task {
        task: Option<u64>,
        answer: oneshot::Sender<Option<TaskReport>>,
    },
    /// What the stop key does, asked for by `client`, but that agents may act again at once: what
    /// is under way is taken back, the task under way ends as stopped by the client, and the
    /// right to act is given up. The answer is the task it ended, if one was under way.
    Stop {
        client: String,
        /// Only this task, and nothing when it is not the one under way.
        task: Option<u64>,
        answer: oneshot::Sender<Option<u64>>,
    },
    /// More words of `client`'s for the task `task`, which a client gave. They are not the user's:
    /// what waits for the user goes on waiting for them.
    Say {
        client: String,
        task: u64,
        text: String,
        answer: oneshot::Sender<Said>,
    },
    /// `text` for Live as the user's words, on behalf of `client`: it reaches the model as if
    /// the user had said it, and Live answers and acts as after speech. The answer is why it did
    /// not, in words for the client: Live is off.
    LiveSay {
        client: String,
        text: String,
        answer: oneshot::Sender<Result<(), String>>,
    },
    /// A line for the session's records, which gets the core's clock.
    Record(serde_json::Value),
    /// The same of the commands that a client is about to run, a line each: a text they type may be
    /// a password, as in what a model writes.
    RecordCommands {
        commands: String,
        record: serde_json::Value,
    },
    /// Where an action of a client's lands, by the flow every caller's action goes through: the
    /// control its description names, checked against the frame and the window; and whether it
    /// goes, when the session's hand has a `check` of its own ([`hand::Hand::check`]).
    Locate(Box<Locate>),
    /// The leave for so many actions of a client's, asked for once it holds the right to act:
    /// whether the work is still the one there was when it called ([`Handle::works`]). They then go
    /// to the gate, all at once, under the epoch of that right, which voids them from then on.
    MayGo {
        work: Work,
        actions: u32,
        answer: oneshot::Sender<Leave>,
    },
}

/// What [`Outside::Locate`] asks.
#[derive(Debug)]
pub struct Locate {
    /// The work there was when the client called ([`Handle::works`]).
    pub work: Work,
    /// The client's name.
    pub client: String,
    /// The command as the client wrote it.
    pub line: String,
    pub action: ra_protocol::Action,
    /// The control the line names by its number, with what that number stands for in the list
    /// the client was given: the action goes to its place, not to its own.
    pub numbered: Option<(ra_commands::Target, Option<Meant>)>,
    /// The question the client has the user asked before it.
    pub confirm: Option<String>,
    /// The frame its points are in, as the gate noted it.
    pub frame: ra_protocol::FrameId,
    pub geometry: ra_protocol::Geometry,
    pub frontmost: Option<ra_protocol::Frontmost>,
    pub elements: Option<ra_protocol::Elements>,
    /// The app the client's last act left in front, which it is working in; `None` before its
    /// first.
    pub working_in: Option<ra_protocol::Frontmost>,
    pub answer: oneshot::Sender<Result<Placed, NotPlaced>>,
}

/// An action of a client's, located ([`Outside::Locate`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub action: ra_protocol::Action,
    /// The frame to act on, when a newer one than the client's showed the target.
    pub frame: Option<ra_protocol::FrameId>,
    /// How its target was found, in words for the records; empty when it names none.
    pub how: String,
    /// The question to put to the user before it, unless the client has one: its point was found
    /// on the picture only, or the hand asks.
    pub confirm: Option<String>,
    /// The app whose control it lands on ([`ra_protocol::Act::target_pid`]).
    pub pid: Option<i64>,
    /// That control ([`ra_protocol::Act::control`]).
    pub control: Option<ra_protocol::Element>,
}

/// Why an action of a client's should not run ([`Outside::Locate`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotPlaced {
    /// Agents were stopped, or the user took over or said something new, since the client called.
    Outlived,
    /// Its target is not there, or cannot be told, in words for the client.
    NotFound(String),
    /// The hand does not let it go, and why.
    Refused(String),
}

/// What became of text taken as the user's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Taken {
    /// It started this task.
    Started(u64),
    /// This task was under way: a client's text did nothing ([`Outside::Text`]), the user's went
    /// to it as words they said since it began.
    UnderWay(u64),
    /// It is an instant command: its action runs at once, without a model, and no task starts.
    Instant,
    /// No task started, for this reason in words: the session's budget is used up.
    Refused(String),
}

/// What became of a client's words for a task ([`Outside::Say`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Said {
    /// The task heard them.
    Told,
    /// It is paused: only the user lets it go on, so they are kept, whatever they mean, and it hears
    /// them when it does.
    Kept,
    /// It is not under way any more, and no other task hears them.
    Over,
}

/// How a task stands.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskReport {
    pub id: u64,
    pub text: String,
    pub phase: TaskPhase,
    /// What its agents showed the user with `say` and `ask`, oldest first.
    pub said: Vec<String>,
    /// The text it ended with: the model's `done` or `fail`, or why it stopped. `None` while it
    /// runs, and for an end with no text.
    pub ended_with: Option<String>,
    /// From its start to its end, or to now while it is under way.
    pub ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskPhase {
    Running,
    /// An agent asked the user something and waits for the answer.
    WaitingUser,
    /// A persistent task, or one whose added code broke, stands still until the user says that it
    /// goes on.
    Paused(StoppedBy),
    Done,
    /// The model said it cannot be done, or the session gave up on it.
    Failed,
    /// It was stopped before its end. It is over: what the user asks for next is a new task.
    Stopped(StoppedBy),
}

/// What stopped or paused a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoppedBy {
    /// The user took the mouse or the keyboard.
    Takeover,
    /// The user stopped it: the stop key, Escape twice, or "stop" said or typed.
    User,
    /// A permission the app needs was taken away.
    Permission,
    /// The displays changed.
    Displays,
    /// The shell can no longer tell the user's input from its own, so nobody may act.
    InputUnseen,
    /// The shell has not seen the screen for a while.
    ScreenUnseen,
    /// A client outside the shell ([`Outside::Stop`]).
    Client,
    /// It reached a limit of the configuration's: one that only the user lets a task go past
    /// ([`Config::limits`]), or the most actions it may take ([`Config::task_max_actions`]).
    Limit,
    /// Code the user added, which has a part in it, failed ([`member::Cx::pause`],
    /// [`cx::Cx::pause`]). It pauses a task of either kind.
    Broke,
}

impl StoppedBy {
    /// In words about the user, for a model or a client outside the shell.
    pub fn in_words(self) -> &'static str {
        match self {
            StoppedBy::Takeover => "the user took the mouse and keyboard",
            StoppedBy::User => "the user stopped it",
            StoppedBy::Permission => "a permission the app needs was taken away",
            StoppedBy::Displays => "the displays changed",
            StoppedBy::InputUnseen => "the app could no longer tell the user's input from its own",
            StoppedBy::ScreenUnseen => "the app could no longer see the screen",
            StoppedBy::Client => "a client outside the app stopped it",
            StoppedBy::Limit => "it reached the limit set for a task's length",
            StoppedBy::Broke => "code the user added, which has a part in it, failed",
        }
    }
}

/// A cutoff shared with the executor, which nothing but a new day takes back. The executor also serves clients
/// outside the core, and must not wait behind queued actions for a budget notice.
#[derive(Clone)]
pub struct Budget(Option<Cutoff>);

#[derive(Clone)]
struct Cutoff {
    limit: f64,
    spent: Spent,
    over: Arc<AtomicBool>,
}

impl Budget {
    fn new(limit: Option<f64>, spent: &Spent) -> Self {
        Self(limit.map(|limit| Cutoff {
            limit,
            spent: spent.clone(),
            over: Arc::new(AtomicBool::new(limit <= spent.so_far())),
        }))
    }

    pub fn spent(&self) -> bool {
        self.0.as_ref().is_some_and(|cutoff| {
            let over = cutoff.over.load(Ordering::Acquire);
            // Another day has begun, with nothing spent of it.
            if over && cutoff.spent.so_far() < cutoff.limit {
                cutoff.over.store(false, Ordering::Release);
                return false;
            }
            over
        })
    }

    fn stop(&self) {
        if let Some(cutoff) = &self.0 {
            cutoff.over.store(true, Ordering::Release);
        }
    }
}

/// The number of the work under way, shared with who serves clients outside the core: what one of
/// them calls belongs to the work there is at that moment, whatever the core has still to hear.
#[derive(Clone, Default)]
pub struct Works(Arc<AtomicU64>);

impl Works {
    pub fn now(&self) -> Work {
        Work(self.0.load(Ordering::Acquire))
    }

    fn next(&self) -> Work {
        Work(self.0.fetch_add(1, Ordering::AcqRel) + 1)
    }
}

/// A running session. Whoever links it to a shell adds and removes the envelopes.
pub struct Handle {
    pub budget: Budget,
    pub works: Works,
    pub to_core: UnboundedSender<FromShell>,
    pub from_core: UnboundedReceiver<ToShell>,
    /// For clients outside the shell; dropping it changes nothing.
    pub outside: UnboundedSender<Outside>,
    /// The steps of the session's tasks, in the order they happen, for the shell to show. They
    /// are not part of the shell's protocol: a shell gets them from whoever links it to the core.
    pub progress: UnboundedReceiver<Progress>,
    /// How the session stands, at its beginning and whenever something of it changes, for the
    /// shell to show: as with the steps, whoever links it to the core passes it on.
    pub standing: UnboundedReceiver<Standing>,
    /// Ends when `to_core` is dropped, or with an error when the shell speaks another protocol
    /// version.
    pub finished: JoinHandle<Result<(), String>>,
}

/// Starts a session on the current tokio runtime. It waits for the shell's `hello`.
///
/// An error says what in the configuration cannot work: no turn-based agent that may act, two
/// agents of one name, an agent whose model is not among `models`, two Live agents.
///
/// Nothing here starts a command-line agent: those of the configuration are left out, and no
/// model is told of them ([`start_with`]).
pub fn start(setup: Setup) -> Result<Handle, String> {
    start_parts(setup, None, Parts::default())
}

/// As [`start`], with `cli_agents` to start the command-line agents of the configuration
/// ([`Config::cli_agents`]) and its browser ([`Config::browser`]).
pub fn start_with(setup: Setup, cli_agents: Arc<dyn CliAgents>) -> Result<Handle, String> {
    start_parts(setup, Some(cli_agents), Parts::default())
}

/// As [`start_with`], or as [`start`] without `cli_agents`, with `parts` of its own in place of
/// the base's hand and rounds. An error, too, when a member of `parts` is no agent of the
/// configuration. When the configuration picks a class with code of its own, that says what they
/// are, and this waits until it has.
pub fn start_parts(
    mut setup: Setup,
    cli_agents: Option<Arc<dyn CliAgents>>,
    mut parts: Parts,
) -> Result<Handle, String> {
    if let Some(names) = &mut setup.config.team {
        let models = || setup.models.keys().cloned().collect();
        names.models.get_or_insert_with(models);
    }
    setup.config = setup.config.resolve()?;
    if cli_agents.is_none() {
        setup.config.cli_agents.agents.clear();
        setup.config.browser.on = false;
    }
    if setup.config.browser.on {
        let browser = ra_cli_agent::CliAgent::browser(BrowserConfig::NAME);
        setup.config.cli_agents.agents.push(browser);
    }
    for code in std::mem::take(&mut setup.config.code) {
        code.adds(&setup.config.agents, &mut parts)?;
    }
    // The first task's first request then finds its connection open.
    for model in setup.models.values() {
        model.warm();
    }
    let (to_core, from_shell) = unbounded_channel();
    let (to_shell, from_core) = unbounded_channel();
    let (outside, from_outside) = unbounded_channel();
    let (steps, progress) = unbounded_channel();
    let (stands, standing) = unbounded_channel();
    let (run, records) = (
        classes::files::run(&setup.config, &setup.models),
        setup.records.clone(),
    );
    let mut session = session::Session::new(setup, parts, to_shell, steps, stands)?;
    records.write(run);
    session.jobs.runner = cli_agents;
    let (budget, works) = (session.budget.clone(), session.works.clone());
    let finished = tokio::spawn(session.run(from_shell, from_outside));
    Ok(Handle {
        budget,
        works,
        to_core,
        from_core,
        outside,
        progress,
        standing,
        finished,
    })
}
