//! One session. A single task of the runtime owns all of its state, so nothing is locked:
//! shell messages, pieces of model replies and timers arrive as inputs, one at a time, and after
//! each the session does whatever has become possible ([`Session::advance`]).

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use ra_commands::{Points, Space};
use ra_model::{Event, LiveOut, Model, Observation};
use ra_protocol::{
    Action, Capability, CaptureTarget, CoreMessage, Epoch, Frame, FrameId, Micros, PROTOCOL,
    Platform, Point, ShellMessage, Show, ShowState, StatusCode,
};
use ra_words::{Wording, say};
use serde_json::json;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::Instant;

use crate::PointsConfig;
use crate::config::{AgentConfig, CheckWhen, Config, DoneCheckConfig, Wake};
use crate::cx::Work;
use crate::hand::Parts;
use crate::locate::Want;
use crate::now;
use crate::numbers::Numbers;
use crate::progress::{self, Step};
use crate::prompt::ResultLine;
use crate::records::Records;
use crate::{FromShell, Outside, Setup, Taken, TaskReport, ToShell, WallClock};

mod action;
mod checks;
mod live;
mod members;
mod policy;
mod recording;
mod request;
mod screen;
mod task;
mod user;
mod whose;

use action::track::{CutShort, Dispatch, Final, LARGE_CHANGE, Stamps, Track, on_screen};
use recording::error_record;
pub(crate) use request::asking::Hedge;
use request::asking::{Backup, Exchange};
use request::reading::{Cmd, Cut, End, Fed, Flow, Last, Run, What, feed};
use task::breaks::Break;
use task::budget::budget_used_up;
use task::course::report;
use task::of_task::{Mind, Task, TaskState, When};
use user::shows::{ToUser, WORDS_SHOWN};
use whose::Whose;

pub use action::effect::Effect;
pub use live::Talk;
pub(crate) use members::info::{Shared, older};
pub use task::limits::{AtLimit, Which};
pub use task::operations::Leave;
pub(crate) use user::pause_talk::ONLY_THE_USER;
pub use user::switches::{Standing, SwitchStands, UnderWay};

pub(crate) fn validate_team(config: &Config) -> Result<(), String> {
    execution_roles(config, config.members.is_some() || !config.code.is_empty())?;
    checks::evidence::Desk::paths(config.checks.as_ref())?;
    crate::member::ours::check(&config.agents)
}

/// Validate and identify the actors without opening a model. Settings uses this
/// same check before accepting a new team.
/// `team`: whether one takes the tasks, which may give them to the Live agent.
fn execution_roles(config: &Config, team: bool) -> Result<(usize, Option<usize>), String> {
    let agents = &config.agents;
    for agent in agents {
        // A time a duration cannot hold would stop the session when a task begins, and no
        // time at all would wake the agent without end.
        if agent.wake.iter().any(|wake| {
            matches!(wake, Wake::Every(seconds)
                    if *seconds <= 0.0 || Duration::try_from_secs_f64(*seconds).is_err())
        }) {
            return Err(format!(
                "agent `{}`: a wake `every` must be above 0 seconds",
                agent.name
            ));
        }

        if let Some(check) = &agent.done_check
            && !(check.confidence > 0.0 && check.confidence <= 1.0)
        {
            return Err(format!(
                "agent `{}`: done_check.confidence ({}) must be above 0 and at most 1",
                agent.name, check.confidence
            ));
        }
    }
    // A task is a turn-based agent's: the Live agent takes none.
    let explicit_front = config
        .checks
        .as_ref()
        .and_then(|p| p.live.as_ref())
        .is_some();
    let first_actor = agents
        .iter()
        .position(|agent| agent.may_act && agent.live.is_none())
        // A standalone Live session has no turn-based task. Its agent supplies the
        // session's initial index, but never receives a task or a speculative request.
        .or_else(|| {
            agents.iter().position(|agent| {
                explicit_front && agent.live.is_some_and(|l| l.alone || config.read_only())
                    || team && agent.may_act && agent.live.is_some()
            })
        })
        .ok_or("no agent may act")?;
    let mut live_agents = agents
        .iter()
        .enumerate()
        .filter(|(_, agent)| agent.live.is_some());
    let live_agent = live_agents.next();
    if let (Some((_, one)), Some((_, other))) = (live_agent, live_agents.next()) {
        return Err(format!(
            "`{}` and `{}` both have `live`: a session has one Live agent",
            one.name, other.name
        ));
    }
    if let Some((_, agent)) = live_agent {
        let config = agent;
        let name = &config.name;
        if !config.may_act && !explicit_front {
            return Err(format!(
                "agent `{name}` has `live` and must have `may_act`: it acts through the gate"
            ));
        }
        let beside = |check: &DoneCheckConfig| check.when == CheckWhen::AfterActions;
        if !config.wake.is_empty()
            || config.hedge.is_some()
            || config.done_check.as_ref().is_some_and(beside)
            || config.when_stuck.is_some()
            || config.route.is_some()
        {
            return Err(format!(
                "agent `{name}` has `live`: `wake`, `hedge`, `done_check`, `when_stuck` and \
                     `route` are a turn-based agent's"
            ));
        }
        let idle = config.live.map_or(0.0, |live| live.idle_off_s);
        // A time a duration cannot hold would stop the session when Live is turned on.
        if idle <= 0.0 || Duration::try_from_secs_f64(idle).is_err() {
            return Err(format!("agent `{name}`: live.idle_off_s must be above 0"));
        }
    }
    let live_agent = live_agent.map(|(i, _)| i);

    Ok((first_actor, live_agent))
}

/// What reaches the session besides the shell's messages.
enum Inner {
    /// A piece of a model's reply; `None` when its stream is over.
    Model {
        id: u64,
        item: Option<Result<Event, ra_model::Error>>,
    },
    /// What becomes of the question `id` (`asks.rs`).
    Asked {
        id: u64,
        events: Vec<checks::asks::Event>,
    },
    Timer(Timer),
    /// The engine of a policy back from the worker, with what it did there.
    Policy(Box<policy::Back>),
    /// What a Live session of the model reported; `link` tells the sessions apart.
    Live {
        link: u64,
        event: LiveOut,
    },
    /// The team's own Live asked for something, the one that was on as this number.
    LiveAsks(u64),
    /// A step of a task, for the Live agent that follows it.
    LiveStep(Box<progress::Progress>),
    /// Something from the command-line agent that does the job of this number.
    Job(u64, ra_cli_agent::Event),
    /// Something a member written in code asks for (`written.rs`).
    Ordered(crate::member::Ordered),
}

enum Timer {
    /// Nothing to note: something the session waits for may be due.
    Tick,
    /// An agent's `every` wake, of one task.
    Every {
        agent: usize,
        task: u64,
        seconds: f64,
    },
    /// The time an agent's reply has to begin before its backup model is asked too.
    Hedge { agent: usize, run: u64 },
    /// Live's next frame or its idle limit may be due.
    Live,
}

pub(crate) struct Session {
    /// The number of the work under way.
    work: Work,
    replaced: members::replaced::Replaced,
    config: Config,
    records: Records,
    whose: Whose,
    /// The frame whose controls were written down last, and how many they were.
    controls_of: Option<(FrameId, usize)>,
    clock: Arc<dyn WallClock>,
    began: Instant,
    out: UnboundedSender<ToShell>,
    /// Where the steps of the tasks go.
    steps: UnboundedSender<progress::Progress>,
    /// What the task is doing now, by the steps that went there.
    line: now::Line,
    /// Where it goes how the session stands, and what went there last (`switches.rs`).
    stands: UnboundedSender<Standing>,
    stood: Option<Standing>,
    /// What is done at once, beside the task (`operations.rs`).
    operation: Option<task::operations::Operation>,
    inner: UnboundedSender<Inner>,
    inner_queue: Option<UnboundedReceiver<Inner>>,
    agents: Vec<Agent>,
    world: World,
    task: Option<Task>,
    /// The tasks before this one that a new one is told of (`earlier.rs`).
    earlier: task::earlier::Earlier,
    /// The user's memory, as far as this session goes (`memory.rs`).
    memories: task::memory::Memories,
    /// The tasks before this one, oldest first, for clients outside the shell.
    past: VecDeque<TaskReport>,
    /// The agent the session wants to hold the right to act.
    actor: usize,
    first_actor: usize,
    /// Who has the right to act, and who is to have it (`right.rs`).
    right: action::right::Right,
    next_action: u64,
    next_run: u64,
    next_task: u64,
    next_pause: u64,
    next_notice: u64,
    /// What this session has spent; what the budget counts is [`crate::Config::spent`].
    cost_usd: f64,
    shown_state: Option<ShowState>,
    shown_cost: f64,
    pub(crate) budget: crate::Budget,
    /// The number of `work`, for others.
    pub(crate) works: crate::Works,
    /// The shell sees the screen no more, since when, or since the task was let go on, and why.
    capture_down: Option<task::pause::Unseen>,
    /// What the shell was told to capture, and what is known of the displays (`screens.rs`).
    captured: Option<CaptureTarget>,
    screens: screen::screens::Screens,
    /// The shell said that it can no longer tell the user's input from its own, and why, and not
    /// yet that it can again.
    input_unseen: Option<Option<Wording>>,
    /// The shell hides the screen from the models, and has not said that it shows it again
    /// (`hidden.rs`).
    hiding: bool,
    instants: task::instants::Instants,
    /// The shell's: a Mac's until it says hello.
    platform: Platform,
    /// The words heard so far of what the user is saying, and when they last changed.
    words: Option<(String, Instant)>,
    /// The request made on those words, while they may still be what the user says.
    speculation: Option<request::speculation::Speculation>,
    /// The policy that runs, whoever gave it (`policy/mod.rs`).
    policy: policy::Policies,
    /// The `sent_us` of the shell's last message and when it arrived: the shell's clock.
    shell_clock: Option<(Micros, Instant)>,
    /// Several agents on one task, and each agent's time and cost (`team.rs`).
    books: task::books::Books,
    desk: checks::evidence::Desk,
    /// The Live agent and its session with the model, while the user has Live on (`live/mod.rs`).
    live_mode: live::LiveMode,
    /// The close-ups that were asked for (`zoom.rs`), the controls looked for by name (`find.rs`) and the
    /// looks of the team's own: whoever asks does it by `looks.rs`.
    zooms: screen::zoom::Zooms,
    finds: action::find::Finds,
    looks: screen::looks::Own,
    /// What teams that think asked for (`info.rs`).
    facts: members::info::Facts,
    /// The requests to models that are out (`requests.rs`).
    requests: request::requests::Requests,
    /// The questions out (`asks.rs`).
    asks: checks::asks::Asks,
    /// The small model that answers yes or no about a screenshot, when one is configured
    /// (`judge.rs`).
    judge: Option<checks::judge::Judge>,
    /// The model that is asked whether the task is finished when its agent says so: the one an agent
    /// names for that, or the judge.
    checker: Option<checks::judge::Judge>,
    /// What was said since the task under way was paused.
    talk: user::pause_talk::Talk,
    /// The targets being located, the shell's and the pointing model's answers they wait for
    /// (`locate.rs`).
    locates: action::locate::Locates,
    arriving: action::arriving::Arriving,
    /// The shell types a text that is still being written, as it said in its hello (`typing.rs`).
    types_more: bool,
    /// It has the text of a whole page (`page_text.rs`).
    reads_pages: bool,
    /// The app the agents work in (`working.rs`).
    working: screen::working::Working,
    /// The screen when the user last began to speak or type, for their words (`began.rs`).
    user_began: Option<task::began::Began>,
    /// The app in front, and the one that was before it (`app_before.rs`).
    apps: screen::app_before::Apps,
    /// The work handed to command-line agents (`jobs.rs`).
    pub(crate) jobs: members::jobs::Jobs,
    /// What the user is asked on the card (`questions.rs`).
    questions: user::questions::Questions,
    /// The members written in code and the work they give (`written.rs`).
    members: members::written::Members,
    /// The user is saying something with the talk key: what they say is not known yet.
    user_talks: bool,
    /// The pause that stood when they began to: what they say is said to that one.
    talks_to: Option<u64>,
}

/// What the shell has reported.
struct World {
    frame: Option<Seen>,
    /// ID of the last picture. Heartbeats advance the frame ID without changing this.
    picture: FrameId,
    epoch: Epoch,
    actions: HashMap<String, Track>,
    held: Vec<String>,
    changes: screen::changes::Changes,
    /// The controls of the window in front beyond what a frame's own read reached (`whole.rs`).
    whole: screen::whole::Whole,
    /// The key frames of the last seconds, for `recent` (`recent.rs`).
    recent: screen::recent::Recent,
    /// The frames of the last seconds, to tell what an action did (`effect.rs`).
    past: screen::past::Past,
    /// The numbers of the front window's controls, as the newest frame has them.
    numbers: Numbers,
    /// Where the last action at a point went, and the window it went to.
    aimed: Option<(Option<(i64, u32)>, Point)>,
}

struct Seen {
    meta: Frame,
    jpeg: Bytes,
    /// Its picture came while the shell hid the screen: all black, for no model (`hidden.rs`).
    hidden: bool,
    received: Instant,
    sent_us: Micros,
    /// The time of the controls' numbers on it ([`Numbers::now`]).
    numbers: u64,
}

impl Seen {
    /// The window in front: the app's process and the window's number, 0 for an app without one.
    fn window(&self) -> Option<(i64, u32)> {
        let front = self.meta.frontmost.as_ref()?;
        Some((
            front.pid,
            front.window.as_ref().map_or(0, |window| window.id),
        ))
    }
}

struct Agent {
    config: AgentConfig,
    model: Arc<dyn Model>,
    points: Points,
    backup: Option<Backup>,
    /// What it has of the task under way.
    mind: Mind,
    /// How many of its replies have been read to their end or cut.
    replies: u64,
    /// The model that is asked beside its requests whether the task is finished (`check.rs`).
    checker: Option<checks::judge::Judge>,
    /// A reply of its model's was used up before its first command: it thinks before it writes,
    /// and its server counts both as one.
    thinks_long: bool,
}

/// How many times the tokens of a reply one may take whose model was seen to use them up on what it
/// thinks first ([`Agent::reply_tokens`]).
const ROOM_TO_THINK: u32 = 3;

impl Agent {
    /// How many tokens a reply of its model may take. The limit is meant for the commands, and a
    /// model on the user's own server that thinks by itself writes none within it, however often
    /// it is asked: once that was seen it has room for both.
    fn reply_tokens(&self) -> u32 {
        let tokens = self.config.max_output_tokens;
        match self.thinks_long {
            true => tokens.saturating_mul(ROOM_TO_THINK),
            false => tokens,
        }
    }
}

/// One request, as whoever made it has it (`requests.rs`), or what stands in the place of one.
#[derive(Clone)]
struct Call {
    id: u64,
    reply_id: String,
    /// The task it was made for.
    task: u64,
    /// The name of the model it went to.
    model: String,
    /// How that model writes points.
    space: Space,
    /// What it was shown of the screen.
    observation: Observation,
    sent: Option<Instant>,
    /// The reply id of the request it backs up.
    hedge_of: Option<String>,
    /// Made on the words heard so far, before the user's text was known.
    speculative: bool,
    /// As [`Hedge::before`].
    before: Option<FrameId>,
}

impl Session {
    pub(crate) fn new(
        setup: Setup,
        mut parts: Parts,
        out: UnboundedSender<ToShell>,
        steps: UnboundedSender<progress::Progress>,
        stands: UnboundedSender<Standing>,
    ) -> Result<Self, String> {
        let Setup {
            config,
            models,
            records,
            clock,
        } = setup;
        // The capture sends a changed frame at most this often; a quiet time no longer than that
        // ends before the next frame could show the screen still changing.
        let frame_ms = 1000.0 / config.capture.max_fps;
        if f64::from(config.settle.quiet_ms) <= frame_ms {
            return Err(format!(
                "settle.quiet_ms ({}) must be longer than the time between frames ({} ms at capture.max_fps {})",
                config.settle.quiet_ms, frame_ms, config.capture.max_fps
            ));
        }
        // Anthropic's models scale down a picture longer than 1568 pixels on a side, and a model
        // would then point on another scale than the one it is told; under 320 a side, text is
        // no longer read.
        let [width, height] = config.capture.max_image;
        if ![width, height]
            .iter()
            .all(|side| (320..=1568).contains(side))
        {
            return Err(format!(
                "capture.max_image is {width}x{height}: each side must be 320 to 1568 pixels"
            ));
        }
        if config.task_max_actions == Some(0) {
            return Err("task_max_actions must be at least 1; leave it out for no limit".into());
        }
        // A time a duration cannot hold would stop the session when a task begins.
        config.limits.check()?;
        for (name, seconds) in [
            ("persistent_pause_s", config.persistent_pause_s),
            ("persistent_stale_s", config.persistent_stale_s),
            ("persistent_watch_s", config.persistent_watch_s),
        ] {
            if seconds <= 0.0 || Duration::try_from_secs_f64(seconds).is_err() {
                return Err(format!("{name} must be above 0"));
            }
        }
        if config.retry.in_a_row == 0 {
            return Err("retry.in_a_row must be at least 1".into());
        }
        if config.persistent_watches == 0 {
            return Err("persistent_watches must be at least 1".into());
        }
        let still = config.wait_still;
        if f64::from(still.quiet_ms) <= frame_ms || still.limit_ms < still.quiet_ms {
            return Err(format!(
                "wait_still: quiet_ms ({}) must be longer than the time between frames \
                 ({frame_ms} ms at capture.max_fps {}), and limit_ms ({}) no shorter than quiet_ms",
                still.quiet_ms, config.capture.max_fps, still.limit_ms
            ));
        }
        let team = parts.outermost.is_some() || config.members.is_some();
        let (first_actor, live_agent) = execution_roles(&config, team)?;
        let mut config = config;
        members::written::team_of(&mut config, &mut parts, &models)?;
        let nobody: Arc<dyn Model> = Arc::new(members::think::Nobody);
        let mut agents = Vec::new();
        let mut on_done = None;
        for agent in &config.agents {
            if agents
                .iter()
                .any(|other: &Agent| other.config.name == agent.name)
            {
                return Err(format!("two agents are called `{}`", agent.name));
            }
            let model = match agent.thinks() {
                true => {
                    let own = parts.members.get(&agent.name);
                    if own.is_none_or(|own| own.round.is_none()) {
                        return Err(format!(
                            "agent `{}` has no model, and no code that thinks up its steps",
                            agent.name
                        ));
                    }
                    &nobody
                }
                false => models.get(&agent.model).ok_or_else(|| {
                    format!(
                        "agent `{}` uses the model `{}`, which is not among the session's models",
                        agent.name, agent.model
                    )
                })?,
            };
            let backup = match &agent.hedge {
                None => None,
                Some(hedge) => Some(Backup {
                    after: Duration::from_millis(hedge.after_ms),
                    model: models.get(&hedge.model).cloned().ok_or_else(|| {
                        format!(
                            "agent `{}` hedges with the model `{}`, which is not among the session's models",
                            agent.name, hedge.model
                        )
                    })?,
                    points: points(hedge.points),
                    observation: request::shown::backup(agent, &**model, &*models[&hedge.model]),
                }),
            };
            let checks = |when| checks::judge::Judge::of_agent(agent, model, &models, when);
            on_done = on_done.or_else(|| checks(CheckWhen::OnDone));
            agents.push(Agent {
                config: agent.clone(),
                model: model.clone(),
                points: points(agent.points),
                backup,
                mind: Mind::new(&config, agent),
                replies: 0,
                checker: checks(CheckWhen::AfterActions),
                thinks_long: false,
            });
        }
        let policy = policy::Policies::new(&mut config, &models)?;
        let books = task::books::Books::new(config.agents.len());
        let desk = checks::evidence::Desk::new(&config, &models)?;
        let judge = checks::judge::Judge::new(&config, &models)?;
        let checker = on_done.or_else(|| judge.clone());
        let locates = action::locate::Locates::new(&config, &models)?;
        let (inner, inner_queue) = unbounded_channel();
        let members = members::written::Members::new(&mut parts, &config, &models, &inner)?;
        let looks = screen::looks::Own::new(parts.looks.clone())?;
        Ok(Self {
            work: Work::default(),
            replaced: members::replaced::Replaced::new(parts, &config, models)?,
            budget: crate::Budget::new(config.budget_usd, &config.spent),
            works: crate::Works::default(),
            requests: request::requests::Requests::new(config.budget_usd),
            asks: checks::asks::Asks::default(),
            config,
            controls_of: None,
            clock,
            began: Instant::now(),
            out,
            steps,
            line: now::Line::default(),
            stands,
            stood: None,
            operation: None,
            inner,
            inner_queue: Some(inner_queue),
            agents,
            desk,
            world: World {
                frame: None,
                picture: 0,
                epoch: 0,
                actions: HashMap::new(),
                held: Vec::new(),
                changes: Default::default(),
                whole: Default::default(),
                recent: Default::default(),
                past: Default::default(),
                numbers: Default::default(),
                aimed: None,
            },
            task: None,
            earlier: task::earlier::Earlier::new(records.forgotten().clone()),
            records,
            whose: Whose::default(),
            memories: task::memory::Memories::default(),
            past: VecDeque::new(),
            actor: first_actor,
            first_actor,
            right: Default::default(),
            next_action: 0,
            next_run: 0,
            next_task: 0,
            next_pause: 0,
            next_notice: 0,
            shown_state: None,
            cost_usd: 0.0,
            shown_cost: 0.0,

            capture_down: None,
            captured: None,
            screens: screen::screens::Screens::default(),
            input_unseen: None,
            hiding: false,
            instants: Default::default(),
            platform: Platform::Macos,
            words: None,
            speculation: None,
            policy,
            shell_clock: None,
            books,
            live_mode: live::LiveMode::of(live_agent),
            zooms: screen::zoom::Zooms::default(),
            finds: action::find::Finds::default(),
            looks,
            facts: members::info::Facts::default(),
            judge,
            checker,
            talk: user::pause_talk::Talk::default(),
            locates,
            arriving: action::arriving::Arriving::default(),
            types_more: false,
            reads_pages: false,
            working: screen::working::Working::default(),
            user_began: None,
            apps: Default::default(),
            jobs: members::jobs::Jobs::default(),
            questions: user::questions::Questions::default(),
            members,
            user_talks: false,
            talks_to: None,
        })
    }

    pub(crate) async fn run(
        mut self,
        mut from_shell: UnboundedReceiver<FromShell>,
        mut outside: UnboundedReceiver<Outside>,
    ) -> Result<(), String> {
        let mut inner = self.inner_queue.take().expect("a session runs once");
        // The configuration may have it on for a team that has no use for it.
        self.config.persistent &= self.why_not(user::switches::Switch::Persistent).is_none();
        let result = loop {
            tokio::select! {
                biased;
                message = from_shell.recv() => match message {
                    Some(message) => {
                        if let Err(error) = self.on_shell(message) {
                            break Err(error);
                        }
                    }
                    None => break Ok(()),
                },
                Some(input) = inner.recv() => self.on_inner(input),
                Some(asked) = outside.recv() => self.on_outside(asked),
                happened = self.replaced.next(), if self.replaced.busy() => {
                    self.on_replaced(happened);
                }
            }
            self.advance();
            self.mind_the_right();
            self.whose.turn_ends();
        };
        // What a client did may still wait on the clients' own channel when the shell's closes.
        while let Ok(asked) = outside.try_recv() {
            if matches!(asked, Outside::Record(_) | Outside::RecordCommands { .. }) {
                self.on_outside(asked);
            }
        }
        self.break_off(Break::Left);
        self.jobs_gone(&mut inner).await;
        self.record_actions_left();
        self.write_books();
        self.records.none_open();
        self.memory_sources();
        self.records.end();
        result
    }

    // ---- inputs ----

    fn on_shell(&mut self, from: FromShell) -> Result<(), String> {
        let now = Instant::now();
        // The microphone's pieces come 25 to 50 times a second and say nothing but that they
        // came: Live's own records count them. Nor is it kept when each key was pressed: Live's
        // records say that the user took over.
        if !matches!(
            from.message,
            ShellMessage::LiveMic(_) | ShellMessage::LiveInput(_)
        ) {
            self.record_shell(&from, now);
        }
        self.shell_clock = Some((from.sent_us, now));
        if let ShellMessage::Frame(frame) = &from.message
            && !self.looks_at_it(frame)
        {
            return Ok(());
        }
        self.policy_input(&from.message, &from.block, from.sent_us);
        match from.message {
            ShellMessage::Hello(hello) => {
                if hello.protocol != PROTOCOL {
                    return Err(format!(
                        "the shell speaks `{}` and this core speaks `{PROTOCOL}`",
                        hello.protocol
                    ));
                }
                self.platform = hello.platform;
                let can = |what| hello.capabilities.contains(&what);
                self.locates.shell = can(Capability::Locate);
                self.types_more = can(Capability::TypeMore);
                self.reads_pages = can(Capability::PageText);
                self.on_displays(hello.displays, from.sent_us);
            }
            ShellMessage::Frame(mut meta) => {
                if !from.block.is_empty() {
                    self.seen_again(meta.captured_us);
                }
                // A heartbeat comes without an image: the picture is the last one's.
                let (jpeg, hidden) = match &self.world.frame {
                    Some(previous) if from.block.is_empty() => {
                        (previous.jpeg.clone(), previous.hidden)
                    }
                    _ => {
                        self.world.picture = meta.frame_id;
                        self.records.picture(meta.frame_id, &from.block);
                        (from.block, self.hiding)
                    }
                };
                // While one of our actions is under way, until the screen settles after it, what
                // changes is taken to be its doing.
                let ours = self.world.actions.values().any(Track::open);
                let fresh = self.world.changes.note(&meta, now, ours);
                let world = &mut self.world;
                world.whole.frame(&mut meta, &world.changes, now);
                let key =
                    !hidden && (world.recent).note(&meta, &jpeg, fresh, &mut world.changes, now);
                self.live_frame(&meta.changed);
                self.works_shown(&meta);
                self.world.past.note(&meta, &jpeg);
                self.world.frame = Some(Seen {
                    meta,
                    jpeg,
                    hidden,
                    received: now,
                    sent_us: from.sent_us,
                    numbers: 0,
                });
                self.number();
                self.follow_what_came();
                self.memory_sees_the_front();
                if key {
                    self.keeps_older();
                }
                self.notes_the_app();
                self.began_there();
                self.members_see();
                self.watch_frame(now);
                if fresh >= LARGE_CHANGE && !ours {
                    self.replan();
                }
            }
            ShellMessage::Elements(read) => {
                let world = &mut self.world;
                if let Some(newest) = world.frame.as_mut() {
                    world.whole.read(read, &mut newest.meta, &world.changes);
                    self.number();
                }
            }
            ShellMessage::Holder(holder) => self.right_changed(holder),
            ShellMessage::Refused(refused) => self.right_refused(refused, now),
            ShellMessage::Receipt(receipt) => self.on_receipt(receipt, now),
            ShellMessage::Settled(settled) => {
                let id = settled.action_id.clone();
                if let Some(track) = self.world.actions.get_mut(&id) {
                    // Both on the shell's clock: after the action's last event.
                    let posted = track.times.and_then(|times| times.inject_end_us);
                    let after = |at: Micros| posted.map(|posted| at.saturating_sub(posted) / 1000);
                    let step = Step::Settled {
                        action_id: id.clone(),
                        changed_after_ms: settled.first_change_us.and_then(after),
                        rest_after_ms: after(settled.settled_us),
                        no_change: settled.no_change,
                        timed_out: settled.timed_out,
                    };
                    track.settled = Some(settled);
                    let (task, steps, front) = (track.task, track.steps, track.front);
                    let opens = matches!(track.action, Action::Open { .. });
                    self.worked(opens, front);
                    self.notes_the_app();
                    self.record_action(&id);
                    self.tell_late(&id);
                    if steps {
                        self.step(task, step);
                    }
                }
            }
            // Kept in the records above, where the time the action waited for the user's word
            // shows; the receipt says what became of the action. A question about an action of
            // a client outside the session is no step of its task.
            ShellMessage::Confirmation(confirmation) => {
                if let Some(track) = self.world.actions.get_mut(&confirmation.action_id) {
                    track.asked = !track.guarded;
                    let confirm = Step::Confirm {
                        action_id: confirmation.action_id,
                        state: confirmation.state,
                        by: confirmation.by,
                        text: confirmation.text,
                        timeout_ms: confirmation.timeout_ms,
                        about: confirmation.about,
                    };
                    let task = track.task;
                    self.step(task, confirm);
                }
            }
            // The task they were for is over: they are none for the next, and begin none.
            ShellMessage::UserText(user)
                if user.task.is_some() && user.task != self.under_way() => {}
            ShellMessage::UserText(user) => {
                // While an agent holds the right, the shell voids the epoch the words came
                // under, right after giving them to the core.
                let voided = self.right.is_an_agent_s().then_some(self.world.epoch);
                self.memories.now.clone_from(&user.text);
                self.on_user_text(user.text, voided);
                self.memory_has_said();
            }
            ShellMessage::UserWords(words) => self.on_words(words.text, now),
            ShellMessage::UserSpeech(speech) => {
                self.user_talks = speech.speaking;
                self.talks_to = self.pause_now();
            }
            // Kept in the records above. The start key resumes nothing: a task that was stopped
            // is over, and the shell's own part of the key opens the box for a new one. It and
            // the talk key mark the moment the user began their words.
            ShellMessage::Hotkey(hotkey) => {
                self.answers_with(&hotkey);
                self.began_key(&hotkey);
            }
            ShellMessage::Status(status) => {
                let why = status.detail.clone();
                match status.code {
                    // A gap of one blank sample is reported too: said once, until capture is back.
                    StatusCode::CaptureStopped if self.capture_down.is_some() => {
                        self.capture_stopped(why, from.sent_us);
                    }
                    StatusCode::CaptureStopped => {
                        self.capture_stopped(why.clone(), from.sent_us);
                        self.policy_held(&say!("why.unseen"));
                        self.notice(match why {
                            Some(why) => say!("notice.unseen_as", why = why),
                            None => say!("notice.unseen"),
                        });
                    }
                    StatusCode::InputMonitorFailed => {
                        self.input_unseen = Some(why.clone());
                        self.notice(match why {
                            Some(why) => say!("notice.input_unseen_as", why = why),
                            None => say!("notice.input_unseen"),
                        });
                    }
                    StatusCode::CaptureResumed => self.capture_down = None,
                    StatusCode::InputMonitorRecovered => self.input_unseen = None,
                    StatusCode::ScreenHidden => self.on_hiding(true, status.detail),
                    StatusCode::ScreenShown => self.on_hiding(false, None),
                    StatusCode::PermissionsChanged
                    | StatusCode::AllowedAppsChanged
                    | StatusCode::UtteranceTimes
                    // Kept in the records above: the core's own Live, if it was on, hears
                    // `live.stop` beside it.
                    | StatusCode::LiveStopped => {}
                }
            }
            ShellMessage::LiveStart(start) => self.live_start(start),
            ShellMessage::LiveStop(_) => self.live_stop(),
            ShellMessage::LiveMic(mic) => self.live_mic(mic, from.block),
            ShellMessage::LiveSpeech(speech) => self.live_speech(speech.speaking),
            ShellMessage::LiveInput(input) => {
                self.types(input.own_box);
                // While an agent has the right to act, the gate tells the rest as it takes it.
                if !input.own_box || !self.right.is_an_agent_s() {
                    self.live_input();
                }
            }
            ShellMessage::LiveHeard(heard) => self.live_heard(&heard.text),
            ShellMessage::LiveMuted(mic) => self.live_muted(mic.muted),
            ShellMessage::Persistent(switch) => self.turns_persistent(switch.on),
            ShellMessage::ZoomResult(result) => self.on_zoom_result(result, from.block),
            ShellMessage::ZoomFailed(failed) => self.on_zoom_failed(failed),
            ShellMessage::PauseAnswered(answered) => self.on_pause_answered(answered),
            ShellMessage::QuestionAnswered(answered) => self.on_question_answered(answered),
            ShellMessage::QuestionFolder(chosen) => self.on_question_folder(chosen),
            ShellMessage::PolicyAnswered(answered) => self.on_policy_answered(answered),
            ShellMessage::Located(located) => {
                if let Some(located) = self.on_found(located) {
                    self.on_located(located);
                }
            }
            ShellMessage::LocateFailed(failed) => {
                if let Some(failed) = self.on_find_failed(failed) {
                    self.on_locate_failed(failed);
                }
            }
            ShellMessage::OcrResult(result) => {
                if let Some(result) = self.on_page_read(result) {
                    self.on_read(result);
                }
            }
            ShellMessage::OcrFailed(failed) => {
                if let Some(failed) = self.on_page_unread(failed) {
                    self.on_unread(failed);
                }
            }
            ShellMessage::Displays(now) => self.on_displays(now.displays, from.sent_us),
            ShellMessage::Front(front) => self.on_front(front.display),
            ShellMessage::UserAudio(_) => {}
        }
        Ok(())
    }

    fn on_inner(&mut self, input: Inner) {
        match input {
            Inner::Model { id, item } => self.on_model(id, item),
            Inner::Asked { id, events } => self.on_asked(id, events),
            Inner::Timer(Timer::Tick) => {}
            Inner::Timer(Timer::Live) => self.live_timer(),
            Inner::Live { link, event } => self.live_event(link, event),
            Inner::LiveAsks(n) if self.live_is_the(n) => self.live_asks(),
            Inner::LiveAsks(_) => {}
            Inner::LiveStep(step) => self.live_step(*step),
            Inner::Job(id, event) => self.on_job(id, event),
            Inner::Ordered(ordered) => self.on_ordered(ordered),
            Inner::Policy(back) => self.policy_back(*back),
            Inner::Timer(Timer::Hedge { agent, run }) => self.hedge(agent, run),
            Inner::Timer(Timer::Every {
                agent,
                task,
                seconds,
            }) => {
                let running = self
                    .task
                    .as_ref()
                    .is_some_and(|now| now.id == task && now.state != TaskState::Ended);
                if running {
                    // The agent that acts is asked when its actions are over and the screen is
                    // at rest: woken by the clock, it would be asked over an action that still
                    // waits, on the screenshot from before it.
                    if agent != self.actor {
                        self.agents[agent].mind.wakes();
                    }
                    self.after(
                        Duration::from_secs_f64(seconds),
                        Timer::Every {
                            agent,
                            task,
                            seconds,
                        },
                    );
                }
            }
        }
    }

    /// What a client outside the shell asks.
    fn on_outside(&mut self, asked: Outside) {
        match asked {
            Outside::Text {
                client,
                text,
                answer,
            } => {
                let taken = match self
                    .task
                    .as_ref()
                    .filter(|now| now.state != TaskState::Ended)
                {
                    Some(now) => Taken::UnderWay(now.id),
                    None => {
                        // Before what the text sets off, so that the records say whose it was.
                        self.record(json!({"kind": "outside", "event": "text", "client": client, "text": text}));
                        self.memories.for_client = true;
                        let taken = self.on_user_text(text, None);
                        self.memories.for_client = false;
                        if let (Taken::Started(_), Some(task)) = (&taken, self.task.as_mut()) {
                            task.by_client = true;
                        }
                        taken
                    }
                };
                let _ = answer.send(taken);
            }
            Outside::Task { task, answer } => {
                let found = match (&self.task, task) {
                    (Some(now), None) if now.state != TaskState::Ended => Some(report(now)),
                    (_, None) => None,
                    (Some(now), Some(task)) if now.id == task => Some(report(now)),
                    (_, Some(task)) => self.past.iter().find(|past| past.id == task).cloned(),
                };
                // What the user has deleted no client hears of any more either.
                let forgotten = self.records.forgotten();
                let _ = answer.send(found.filter(|found| !forgotten.has(found.id)));
            }
            Outside::Stop {
                client,
                task,
                answer,
            } => {
                let under_way = (self.task.as_ref()).filter(|now| now.state != TaskState::Ended);
                let another = task.is_some() && under_way.map(|now| now.id) != task;
                let stopped = (!another).then(|| {
                    self.record(json!({"kind": "outside", "event": "stop", "client": client}));
                    self.stop_for(&client)
                });
                let _ = answer.send(stopped.flatten());
            }
            Outside::Say {
                client,
                task,
                text,
                answer,
            } => {
                let _ = answer.send(self.client_says(&client, task, text));
            }
            Outside::LiveSay {
                client,
                text,
                answer,
            } => {
                let _ = answer.send(self.live_say(&client, text));
            }
            Outside::Record(value) => self.record(value),
            Outside::RecordCommands { commands, record } => {
                self.may_have_passwords(&commands);
                self.record(record);
            }
            Outside::MayGo {
                work,
                actions,
                answer,
            } => {
                let _ = answer.send(match work == self.work {
                    true => self.client_may_go(actions),
                    false => Leave::Over,
                });
            }
            Outside::Locate(asked) => {
                let crate::Locate {
                    work,
                    client,
                    line,
                    action,
                    numbered,
                    confirm,
                    frame,
                    geometry,
                    frontmost,
                    elements,
                    working_in,
                    answer,
                } = *asked;
                let screen = action::effect::Screen {
                    window: frontmost.and_then(|front| Some((front.pid, front.window?.id))),
                    elements,
                };
                let basis = action::locate::Basis {
                    frame,
                    geometry,
                    screen: &screen,
                };
                let away = screen::working::Working::in_app(working_in.as_ref()).away(
                    self.world
                        .frame
                        .as_ref()
                        .and_then(|f| f.meta.frontmost.as_ref()),
                );
                let numbered = numbered.map(|(target, control)| {
                    Want::numbered(target.number, target.name.as_deref(), control)
                });
                let asked = action::alone::Client {
                    work,
                    name: client,
                    line,
                    action,
                    confirm,
                    answer,
                };
                self.locate_outside(asked, numbered, basis, away);
            }
        }
    }

    // ---- what has become possible ----

    fn advance(&mut self) {
        if self.budget.spent() {
            self.show_state();
            self.show_standing();
            self.write_books_when_over();
            return;
        }
        self.mind_the_display();
        self.mind_the_limits();
        self.mind_the_pause();
        self.mind_the_reach();
        self.mind_the_questions();
        self.mind_the_members();
        self.looks();
        if self.desk.busy() {
            self.advance_review();
        }
        self.answers_whole();
        self.zooms_overdue();
        self.finds_overdue();
        self.locates_overdue();
        // Before an agent is asked again, which takes what it waited for away.
        self.mind_the_facts();
        self.mind_the_right();
        self.questions_in_turn();
        self.advance_instants();
        self.policy_advance();
        for i in 0..self.agents.len() {
            self.drain(i);
        }
        self.mind_the_awaited();
        self.count_last();
        self.waits_over();
        for i in 0..self.agents.len() {
            if self.ready(i) && self.may_be_asked_now(i) {
                self.before_request(i);
                self.request(i);
            }
        }
        self.speculate();
        self.live_tends();
        self.live_advance();
        self.mind_the_operation();
        self.show_state();
        self.show_standing();
        self.write_books_when_over();
    }

    /// Whether a task is under way: words the user says go to it, and do not start one.
    fn live(&self) -> bool {
        self.task
            .as_ref()
            .is_some_and(|task| task.state != TaskState::Ended)
    }

    // ---- small things ----

    fn send(&self, mut message: CoreMessage) {
        if let CoreMessage::Show(Show {
            text: Some(show), ..
        }) = &mut message
            && let Some(hides) = self.records.passwords().now()
        {
            show.text = show.text.map(&|text| hides.text(text).into_owned());
        }
        self.record(json!({"kind": "core", "message": message}));
        self.passes_out(message);
    }

    fn passes_out(&self, message: CoreMessage) {
        // The shell's end is gone only when the session is ending.
        let _ = self.out.send(ToShell {
            message,
            block: Bytes::new(),
        });
    }

    fn after(&self, delay: Duration, timer: Timer) {
        let inner = self.inner.clone();
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            let _ = inner.send(Inner::Timer(timer));
        });
    }
}

pub(crate) fn points(config: Option<PointsConfig>) -> Points {
    match config {
        None | Some(PointsConfig::Pixels) => Points::Pixels,
        Some(PointsConfig::Scale(max)) => Points::Scale(max),
        Some(PointsConfig::MultipleOf(number)) => Points::MultipleOf(number),
        Some(PointsConfig::Fixed { told, spans }) => Points::Fixed { told, spans },
    }
}

/// A reply's stream closed before its end.
pub(crate) fn unended() -> ra_model::Error {
    ra_model::Error::new(
        ra_model::ErrorKind::Protocol,
        "the reply stopped without an end",
    )
}
