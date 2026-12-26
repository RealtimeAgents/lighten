//! Policies: a step that goes on. A model writes one, and the host runs it on every frame, receipt
//! and timer until its work is over or whoever gave it ends it; meanwhile that one looks on.
//!
//! The [`Engine`] keeps what is known about the screen outside the model, as facts that each
//! rest on the places, controls, times and actions they were read from, and drops a fact as soon
//! as something it rests on changes. Each [`Engine::step`] takes what happened since the last one,
//! runs the policy's `tick` once, and returns the actions it decided on (each with a guard of
//! what the decision rested on), the text it needs read, and what it said. The engine calls
//! nobody and stops for nothing by itself: it carries out, and it tells facts ([`Engine::stands`]).
//! It reads no clock and does no I/O; given the same inputs and the same answers about pictures it
//! does the same, which is how a run is replayed from its records ([`replay`]).

mod act;
mod apart;
mod aside;
mod due;
mod facts;
pub mod helper;
mod host;
pub mod js;
pub mod kept;
mod learned;
mod ledger;
mod over;
pub mod patch;
mod pixels;
mod reel;
pub mod replay;
mod restrict;
mod rounds;
pub mod selftest;
pub mod share;
pub mod shelf;
mod shows;
mod stands;
pub mod tools;
mod wire;
mod worth;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::PathBuf;

use bytes::Bytes;
use ra_protocol::{
    Action, ElementsWhen, Evidence, Frame, FrameId, Guard, Micros, Ocr, OcrFailed, OcrResult,
    Perceive, PerceiveMode, Receipt, ReceiptStatus, Rect, Settled,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub use apart::Apart;
pub use aside::give_way;
pub use facts::around;
pub use js::{Evaluator, Failure, Host, Limits, QuickJs};
pub use learned::learned;
pub use ledger::Ledger;
pub use over::{Over, Ran, changed};
pub use reel::{Reel, Shot};
pub use rounds::{Gave, Moment, Round, brief};
pub use shows::Shows;
pub use stands::{Acted, Failing, Said, Saw, Stands, Ticks, Tried};
pub use tools::Tool;
pub use worth::Worth;

use act::Sent;
use facts::{CONTROLS, FRAME, Source, TIME, derived_key, outcome_key, overlaps};
use host::{PendingRead, Seen, Tape, TickHost, World, rect_key, text_answer};
use ledger::{Standing, Target};
use rounds::Rounds;
use stands::Ticked;

/// The longest a policy may be, and the largest state it may have.
const MOST_SOURCE: usize = 64 << 10;
const MOST_STATE: usize = 64 << 10;
/// Two points this near are the same thing on the screen.
pub(crate) const NEAR_PX: f64 = 24.0;
/// How long a key or button of the policy's stays down after its last word for it: a policy that
/// has died holds nothing for long, and one that lives asks for its key on every tick.
const MOST_HOLD_MS: u32 = 3000;
/// The gate lets go by the same rule and has to hear that word too, but not on every tick: it
/// would take the place of other actions.
const TELL_AGAIN_US: Micros = 500_000;
/// An app may take this long to come to the front after the action that opens it.
const OPENS_WITHIN_US: Micros = 60_000_000;
/// How long a decision stays good when the policy does not say.
const DECISION_MS: u64 = 1000;
/// How long a consequential action's effect may take to show when the policy does not say.
const EFFECT_MS: u64 = 3000;
/// The longest words of a policy's `say`, in characters.
const MOST_SAID: usize = 500;
/// How many different sayings, and how many different actions not sent, are kept.
const TOLD_KEPT: usize = 20;
/// A policy that failed works again once it has not failed for this long.
const WORKS_AGAIN_US: Micros = 1_000_000;
/// Of how many ticks it is kept how they went: a minute of them and more.
const TICKS_KEPT: usize = 4000;
/// The longest question a policy may have the user asked, in characters. A policy words it from
/// what it read on the screen, and a page can write anything there. It goes to the user as it is:
/// the shell marks its line breaks and hidden characters, and says how much of a long one it
/// leaves out.
const MOST_ASKED: usize = 2000;

/// What the user's configuration sets for policies. A setting left out keeps its default; one the
/// engine does not know, or no longer, is passed over.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub limits: LimitsSettings,
    /// The most actions in any one second.
    pub actions_per_second: u32,
}

/// [`Limits`] as the configuration writes them.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LimitsSettings {
    pub tick_ms: u64,
    pub memory_mb: usize,
    pub stack_kb: usize,
    pub queries: u32,
}

impl Default for Settings {
    fn default() -> Self {
        let limits = Limits::default();
        Self {
            limits: LimitsSettings {
                tick_ms: limits.call_ms,
                memory_mb: limits.memory_bytes >> 20,
                stack_kb: limits.stack_bytes >> 10,
                queries: limits.queries,
            },
            actions_per_second: 20,
        }
    }
}

impl Settings {
    fn limits(&self) -> Limits {
        Limits {
            call_ms: self.limits.tick_ms,
            memory_bytes: self.limits.memory_mb << 20,
            stack_bytes: self.limits.stack_kb << 10,
            queries: self.limits.queries,
        }
    }
}

/// What happened since the last step.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    /// A frame and its JPEG; a frame sent without a picture has the picture of the one before.
    Frame {
        frame: Box<Frame>,
        jpeg: Bytes,
    },
    Receipt(Receipt),
    Settled(Settled),
    Ocr(OcrResult),
    OcrFailed(OcrFailed),
}

/// What the engine asks for, and what its host is told at once.
#[derive(Debug, Clone, PartialEq)]
// A step returns a few of them, most of them actions.
#[allow(clippy::large_enum_variant)]
pub enum Output {
    Act(PolicyAct),
    /// Take back these actions, not posted yet.
    Cancel(Vec<String>),
    /// Read this text; its `request_id` is the engine's.
    Ocr(Ocr),
    /// Words of the policy for whoever looks on, when it says them for the first time under its
    /// revision: the same again are only counted ([`Said::times`]).
    Said(String),
    /// What the policy did: its work is over, and it does not tick any more.
    Done(String),
    /// Its ticks fail, and why: told at the second one, as a single one may be the machine's
    /// (a tick that ran too long). `None` once it has worked for a second again.
    Failing(Option<String>),
}

/// An action the policy decided on, for the gate.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PolicyAct {
    pub action_id: String,
    /// The policy's name for it.
    pub name: String,
    pub basis_frame: FrameId,
    pub action: Action,
    pub guard: Guard,
    /// It buys, sends, submits: one at a time, never twice, and its effect must show.
    pub consequential: bool,
    /// For a consequential action: what the user is asked before it runs, unless the session is
    /// pre-authorized.
    pub confirm: Option<String>,
    /// The action as a line, for the records.
    pub line: String,
    /// Keys that are down already and stay down: the gate hears so now and then, and the policy
    /// decided nothing new.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub again: bool,
}

/// What the writer gives: all of a policy, functions that replace the policy's own of the same
/// names, or the policy as it was at an earlier revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Whole(String),
    Patch(String),
    Back(u64),
}

/// A policy that loaded and ran once on what the engine has seen, ready to install.
pub struct Candidate {
    policy: Policy,
    state: Value,
    perceive: Option<Perceive>,
}

impl Candidate {
    pub fn source(&self) -> &str {
        &self.policy.source
    }

    pub fn revision(&self) -> u64 {
        self.policy.revision
    }

    /// How the policy wants the screen captured; `None` for the usual way.
    pub fn perceive(&self) -> Option<Perceive> {
        self.perceive
    }

    /// The state it starts in.
    pub fn state(&self) -> &Value {
        &self.state
    }
}

struct Policy {
    evaluator: Box<dyn Evaluator<TickHost>>,
    /// The JavaScript of the tools it calls, run before it.
    tools: String,
    /// As its writer gave it, patches put in.
    source: String,
    revision: u64,
}

/// What a tick returned, read.
struct Decided {
    state: Value,
    act: Vec<Value>,
    say: Option<String>,
    score: Option<f64>,
    show: Option<String>,
    over: Option<String>,
    done: Option<String>,
}

/// A run of failed ticks, with less than a second of work between them.
struct Failures {
    fact: Failing,
    last_us: Micros,
    told: bool,
}

/// Words of the policy's, said under one revision.
struct Words {
    revision: u64,
    said: Said,
    last_us: Micros,
}

/// The time in which one revision was the policy.
struct Turn {
    revision: u64,
    began: Option<f64>,
    /// `None` until it returned a score of its own.
    best: Option<f64>,
    ran_us: Micros,
}

/// A key or button that is down after the policy's actions.
struct Down {
    key: String,
    /// Since when, or since when the policy last asked for it.
    since_us: Micros,
    /// When the gate was last told that it stays down; `None` when it is on its way up.
    told_us: Option<Micros>,
}

/// What stands behind an action besides what it does; nothing for one like any other.
#[derive(Default)]
struct Consequence {
    transaction: Option<String>,
    effect: Option<String>,
    effect_ms: u64,
    confirm: Option<String>,
    /// It opens another app: the next one to come to the front is the policy's too.
    opens: bool,
}

/// One step's result: what to do, and the step for the records.
#[derive(Debug, Clone)]
pub struct Stepped {
    pub outputs: Vec<Output>,
    pub record: Value,
}

pub struct Engine {
    settings: Settings,
    /// The program that runs a policy's JavaScript in a process of its own; `None`: it runs in
    /// this process.
    helper: Option<PathBuf>,
    world: World,
    policy: Option<Policy>,
    tools: Vec<Tool>,
    /// Of each revision, as its writer gave it.
    sources: BTreeMap<u64, String>,
    /// What the change that made each was for, where its writer said it.
    whys: BTreeMap<u64, String>,
    /// The first revision with the source of the one that is in: one gone back to is no other.
    same_as: u64,
    /// Which one each was made from, both by the first with their source.
    made_from: BTreeMap<u64, u64>,
    state: Value,
    /// The apps its actions may go to, by their processes: the one in front when the policy was
    /// given (the first that is, when none was known then), and those it opened.
    apps: Vec<i64>,
    /// No ticks until [`Engine::release`].
    on_hold: bool,
    /// The policy said its work is done: no ticks until another one is installed.
    done: bool,
    /// How it stands in its own words, for the user, and what it said when its work was done.
    shown: Option<String>,
    did: Option<String>,
    said: VecDeque<Words>,
    /// Actions the policy asked for that were not sent, and why.
    not_sent: VecDeque<Acted>,
    score: Option<f64>,
    /// Of each revision, in their order; the last is the policy's now.
    turns: Vec<Turn>,
    /// The rounds of a task played again and again.
    rounds: Rounds,
    /// What the last tick read that looked at the screen.
    read: BTreeSet<String>,
    /// Up to when the time the policy ran is counted.
    counted_us: Micros,
    /// How the last ticks went, whatever their revision.
    ticked: VecDeque<Ticked>,
    failing: Option<Failures>,
    next_action: u64,
    /// When the actions of the last second were sent.
    recent: VecDeque<Micros>,
    /// Keys and buttons down after the policy's actions.
    held: Vec<Down>,
    /// By the name of a consequential action: its transaction id, and how it stood when this
    /// engine began or stands by what this engine saw of its effect.
    ledger: Ledger,
    /// Tells this engine's ids from those of the session's others.
    generation: u64,
    /// Actions the policy asked for in this step and did not get, with why, for the records.
    refused: Vec<String>,
    /// What was done to the engine since its last record, for the next one: a replay does it too.
    since: Vec<Value>,
    replay: bool,
}

impl Engine {
    /// An engine with no policy yet, its clock starting at `now_us`. Its action ids are
    /// `p{generation}-1`, `p{generation}-2` and on, and its text requests count from
    /// `generation << 32`: the engines of one session, one after another, never share an id,
    /// which the gate would refuse as used before.
    ///
    /// Its policies' JavaScript runs in this process: for a replay, or where the policies are
    /// the caller's own. A session uses [`Engine::isolated`].
    pub fn new(settings: Settings, now_us: Micros, generation: u64) -> Self {
        Self::make(settings, now_us, generation, false)
    }

    /// An engine as [`Engine::new`] makes it, whose policies' JavaScript runs in a process of
    /// its own, one for each policy: `helper` is the program `ra-policy-engine`, which gives
    /// up the network, the file system and other programs before it reads anything. The engine
    /// itself, with the facts, the rules for actions and the ledger, stays here: what comes
    /// back from the process is read as any tick's result. A process that does not answer
    /// within a call's limit and a quarter of a second, that holds more than the policy's
    /// memory and 96 MB, or that ends, is killed; the call is a failed one, and the next call
    /// starts a process again with the same policy and the engine's state.
    pub fn isolated(settings: Settings, now_us: Micros, generation: u64, helper: PathBuf) -> Self {
        let mut engine = Self::make(settings, now_us, generation, false);
        engine.helper = Some(helper);
        engine
    }

    /// The process the installed policy runs in, when it runs in one.
    pub fn process(&self) -> Option<u32> {
        self.policy.as_ref()?.evaluator.process()
    }

    fn make(settings: Settings, now_us: Micros, generation: u64, replay: bool) -> Self {
        Self {
            settings,
            helper: None,
            world: World::new(now_us, replay, generation << 32),
            policy: None,
            tools: Vec::new(),
            sources: BTreeMap::new(),
            whys: BTreeMap::new(),
            same_as: 0,
            made_from: BTreeMap::new(),
            state: Value::Null,
            apps: Vec::new(),
            on_hold: false,
            done: false,
            shown: None,
            did: None,
            said: VecDeque::new(),
            not_sent: VecDeque::new(),
            score: None,
            turns: Vec::new(),
            rounds: Rounds::default(),
            read: BTreeSet::new(),
            counted_us: now_us,
            ticked: VecDeque::new(),
            failing: None,
            next_action: 0,
            recent: VecDeque::new(),
            held: Vec::new(),
            ledger: Ledger::default(),
            generation,
            refused: Vec::new(),
            since: Vec::new(),
            replay,
        }
    }

    /// The engine's first record: what a replay needs to make the same engine.
    pub fn record(&self) -> Value {
        json!({
            "event": "engine",
            "settings": self.settings,
            "started_us": self.world.started_us,
            "generation": self.generation,
            "ledger": self.ledger,
        })
    }

    /// It works in the app of this process, which was in front when it was asked for: the user may have
    /// brought another one to the front while it was written.
    pub fn works_in(&mut self, process: i64) {
        self.apps = vec![process];
    }

    /// The tools its policies may call ([`tools::list`]). Before the first policy.
    pub fn equip(&mut self, tools: Vec<Tool>) {
        self.tools = tools;
    }

    /// Starts from the ledger of the task's engine before this one. Before the first step.
    pub fn carry(&mut self, ledger: Ledger) {
        self.ledger = ledger;
    }

    /// The host did not send this action the last step decided on: it was never posted.
    pub fn not_sent(&mut self, action_id: &str) {
        self.since.push(json!({"not_sent": action_id}));
        let now_us = self.world.now_us;
        if let Some(sent) = self.world.sent.iter_mut().find(|sent| sent.id == action_id) {
            sent.status = Some(ReceiptStatus::Dropped);
            sent.heard_us = now_us;
        }
    }

    /// Nothing more of the policy's happens until [`Engine::release`]: what it has on its way is
    /// taken back, the keys and buttons it holds are let go of, and it does not tick. What comes
    /// in is taken as ever, so that its facts are the screen's when it goes on. A policy held
    /// already is as it was.
    pub fn hold(&mut self, now_us: Micros) -> Vec<Output> {
        let mut out = Vec::new();
        if self.on_hold {
            return out;
        }
        self.since.push(json!({"hold": now_us}));
        self.count_time(now_us);
        self.rounds.hold();
        self.on_hold = true;
        let on_its_way: Vec<String> = (self.world.sent.iter())
            .filter(|sent| !sent.over())
            .map(|sent| sent.id.clone())
            .collect();
        // One taken back too late may have put a key down.
        let let_go = !self.held.is_empty() || !on_its_way.is_empty();
        if !on_its_way.is_empty() {
            out.push(Output::Cancel(on_its_way));
        }
        if let_go {
            self.let_go("held", now_us, &mut out);
        }
        out
    }

    /// The policy held goes on, with the next step.
    pub fn release(&mut self, now_us: Micros) {
        if self.on_hold {
            self.since.push(json!({"release": now_us}));
            self.count_time(now_us);
            self.on_hold = false;
        }
    }

    /// The task's steps that must not happen twice, as they stand now, for the task's next
    /// engine: a step whose action ran with no effect seen is unconfirmed; one whose action
    /// stopped part of the way, or has no result yet, is uncertain.
    pub fn ledger(&self) -> Ledger {
        let mut ledger = self.ledger.clone();
        for (name, entry) in &mut ledger.entries {
            let Some(sent) = self
                .world
                .sent
                .iter()
                .rev()
                .find(|sent| sent.consequential && sent.name == *name)
            else {
                continue;
            };
            entry.target = Some(sent.target.clone());
            if sent.effect_seen || sent.never_posted() {
                continue;
            }
            if sent.status == Some(ReceiptStatus::Applied) {
                entry.standing = Standing::Unconfirmed;
            } else {
                entry.standing = Standing::Uncertain;
                entry.awaited = (!sent.over()).then(|| sent.id.clone());
            }
        }
        ledger
    }

    /// The step, of this engine or carried from the task's last, whose action ran without its
    /// effect showing and that `name` acting on `target` would do again: its name and id.
    fn unconfirmed(&self, name: &str, target: &Target) -> Option<(String, String)> {
        let own = self
            .world
            .sent
            .iter()
            .filter(|sent| sent.consequential && sent.unconfirmed())
            .find(|sent| sent.name == name || sent.target.same(target))
            .map(|sent| {
                (
                    sent.name.clone(),
                    sent.transaction.clone().unwrap_or_default(),
                )
            });
        own.or_else(|| {
            self.ledger
                .entries
                .iter()
                .filter(|(_, entry)| entry.standing == Standing::Unconfirmed)
                .find(|(known, entry)| {
                    *known == name || entry.target.as_ref().is_some_and(|at| at.same(target))
                })
                .map(|(known, entry)| (known.clone(), entry.id.clone()))
        })
    }

    pub fn revision(&self) -> u64 {
        self.policy.as_ref().map_or(0, |policy| policy.revision)
    }

    pub fn source(&self) -> Option<&str> {
        self.policy.as_ref().map(|policy| policy.source.as_str())
    }

    /// Whether a consequential action may have reached the machine in part, or what became of
    /// one is not known, under this engine or the task's earlier ones: nothing consequential
    /// runs until its effect shows.
    pub fn uncertain(&self) -> bool {
        self.ledger.uncertain()
            || self
                .world
                .sent
                .iter()
                .any(|sent| sent.consequential && sent.uncertain())
    }

    /// Loads `change` as revision `revision` and runs it once on what the engine has seen,
    /// without acting: its `init` (for a whole policy) and one `tick`. The state stays over a
    /// patch, and over a way back. Nothing of the engine changes. An error says, for the writer,
    /// why it cannot be installed.
    pub fn prepare(&self, change: Change, revision: u64) -> Result<Candidate, String> {
        let (source, whole) = match change {
            // What was found out under the one before holds for a new one too.
            Change::Whole(source) => {
                let before = learned(self.source().unwrap_or_default());
                let before: Vec<String> = before.into_iter().map(String::from).collect();
                (learned::with(source, &before), true)
            }
            Change::Patch(change) => {
                let current = self
                    .source()
                    .ok_or("there is no policy to patch yet: write a whole one")?;
                let patched = patch::apply(current, &change)?;
                (learned::with(patched, &learned::said(&change)), false)
            }
            Change::Back(to) => match self.sources.get(&to) {
                Some(source) => (source.clone(), false),
                None => return Err(format!("there is no revision {to} to go back to")),
            },
        };
        if source.len() > MOST_SOURCE {
            return Err(format!(
                "the policy is {} bytes; at most {MOST_SOURCE}",
                source.len()
            ));
        }
        let tools = tools::before(&source, &self.tools)?;
        let limits = self.settings.limits();
        let mut evaluator = self.evaluator(&tools, &source)?;
        let mut world = self.world.clone();
        world.tape = Tape::Live(BTreeMap::new());
        let mut state = if self.state.is_null() {
            json!({})
        } else {
            self.state.clone()
        };
        if whole && evaluator.defines("init") {
            let host = TickHost::new(world, limits.queries);
            let (host, made) = evaluator.call("init", &self.state.to_string(), host);
            world = host.world;
            state = parse_state(made.map_err(|failure| format!("init failed: {failure}")))?;
        }
        if let Some(frame) = world.frame.clone() {
            let host = TickHost::new(world, limits.queries);
            let (_, ticked) = evaluator.call("tick", &state.to_string(), host);
            let ticked =
                ticked.map_err(|failure| format!("tick failed on the newest frame: {failure}"))?;
            let decided = decided(&ticked)
                .map_err(|why| format!("tick on the newest frame returned {why}"))?;
            for spec in &decided.act {
                action_name(spec)?;
                act::read(spec, &frame, MOST_HOLD_MS).map_err(|why| {
                    format!("tick on the newest frame asked for an action that {why}")
                })?;
            }
        }
        let perceive = if evaluator.defines("perceive") {
            let host = TickHost::new(self.world.clone(), limits.queries);
            let (_, asked) = evaluator.call("perceive", "null", host);
            let asked = asked.map_err(|failure| format!("perceive failed: {failure}"))?;
            Some(parse_perceive(&asked)?)
        } else {
            None
        };
        // What trying it out left in the policy's own variables is not part of the policy:
        // it starts from its text, as it does again whenever its process is started again,
        // and in a replay.
        drop(evaluator);
        let evaluator = self.evaluator(&tools, &source)?;
        Ok(Candidate {
            policy: Policy {
                evaluator,
                tools,
                source,
                revision,
            },
            state,
            perceive,
        })
    }

    fn evaluator(&self, tools: &str, source: &str) -> Result<Box<dyn Evaluator<TickHost>>, String> {
        let limits = self.settings.limits();
        let evaluator: Box<dyn Evaluator<TickHost>> = match &self.helper {
            Some(helper) => Box::new(Apart::load(helper, tools, source, limits)?),
            None => Box::new(QuickJs::load(tools, source, limits)?),
        };
        match evaluator.defines("tick") {
            true => Ok(evaluator),
            false => Err("the policy has no function tick(env, state)".into()),
        }
    }

    /// Puts in the policy `source` as it was in the midst of its work, in `state`: without its `init`,
    /// and no tick of it tried. For a run over what was recorded.
    fn resume(&mut self, source: &str, state: Value, now_us: Micros) -> Result<(), String> {
        let tools = tools::before(source, &self.tools)?;
        let evaluator = self.evaluator(&tools, source)?;
        let policy = Policy {
            evaluator,
            tools,
            source: source.into(),
            revision: 1,
        };
        self.load(policy, state, now_us);
        Ok(())
    }

    /// Notes what the change that made this revision was for.
    pub fn made_for(&mut self, revision: u64, why: &str) {
        if !why.is_empty() {
            self.whys.insert(revision, why.into());
        }
    }

    /// Makes the candidate the policy, at once, in its state; one that is held stays held. The
    /// transactions stay, so a purchase begun under the last revision is still the same purchase.
    /// Returns the record of the install.
    pub fn install(&mut self, candidate: Candidate, now_us: Micros) -> Value {
        let Candidate { policy, state, .. } = candidate;
        let record = json!({
            "event": "install",
            "since": std::mem::take(&mut self.since),
            "revision": policy.revision,
            "tools": policy.tools,
            "source": policy.source,
            "state": state,
            "now_us": now_us,
            "process": policy.evaluator.process(),
        });
        self.load(policy, state, now_us);
        record
    }

    fn load(&mut self, policy: Policy, state: Value, now_us: Micros) {
        self.count_time(now_us);
        self.turns.push(Turn {
            revision: policy.revision,
            began: self.score,
            best: None,
            ran_us: 0,
        });
        // The functions that made them may be other functions now.
        self.world.facts.forget_derived();
        // Later revisions work in the same app: one written meanwhile is not for another that
        // the user has brought to the front since.
        if self.policy.is_none() && self.apps.is_empty() {
            self.apps.extend(self.world.front());
        }
        self.sources.insert(policy.revision, policy.source.clone());
        let first = self.first_of(policy.revision);
        let before = std::mem::replace(&mut self.same_as, first);
        if first == policy.revision && self.policy.is_some() {
            self.made_from.insert(first, before);
        }
        self.policy = Some(policy);
        self.state = state;
        self.done = false;
        // Another text may say it in other words, or not at all.
        self.shown = None;
        self.score = None;
        self.failing = None;
        self.read.clear();
    }

    /// What happened since the last step, and the time now on the shell's clock: the facts are
    /// brought up to date, the policy's tick runs once, and what it decided is checked.
    pub fn step(&mut self, inputs: Vec<Input>, now_us: Micros) -> Stepped {
        self.step_taped(inputs, now_us, BTreeMap::new(), None)
    }

    fn step_taped(
        &mut self,
        inputs: Vec<Input>,
        now_us: Micros,
        tape: BTreeMap<String, Value>,
        failed: Option<Failure>,
    ) -> Stepped {
        self.world.now_us = now_us;
        self.count_time(now_us);
        self.world.tidy();
        self.world.tape = if self.replay {
            Tape::Replay(tape)
        } else {
            Tape::Live(BTreeMap::new())
        };
        let mut out = Vec::new();
        let mut gone: HashSet<String> = HashSet::from([TIME.to_string()]);
        let recorded: Vec<Value> = inputs.iter().map(input_record).collect();
        for input in inputs {
            self.take(input, now_us, &mut gone);
        }
        self.world.facts.invalidate(gone, |_| false);
        self.watch_time(now_us, &mut out);
        let tick = self.tick(now_us, failed, &mut out);
        let tape = match &self.world.tape {
            Tape::Live(tape) | Tape::Replay(tape) => tape.clone(),
        };
        let record = json!({
            "event": "step",
            "since": std::mem::take(&mut self.since),
            "now_us": now_us,
            "revision": self.revision(),
            "inputs": recorded,
            "tape": tape,
            "tick": tick,
            "refused": std::mem::take(&mut self.refused),
            "state": self.state,
            "outputs": out.iter().map(output_record).collect::<Vec<_>>(),
        });
        Stepped {
            outputs: out,
            record,
        }
    }

    fn take(&mut self, input: Input, now_us: Micros, gone: &mut HashSet<String>) {
        match input {
            Input::Frame { frame, jpeg } => self.frame(*frame, jpeg, gone),
            Input::Receipt(receipt) => {
                let Some(sent) = self
                    .world
                    .sent
                    .iter_mut()
                    .find(|sent| sent.id == receipt.action_id)
                else {
                    // Of an action the task's last engine sent: what became of the step it
                    // stood for is this engine's to know.
                    self.ledger.heard(&receipt);
                    return;
                };
                sent.status = Some(receipt.status);
                sent.reason = receipt.reason;
                sent.detail = receipt.detail;
                sent.heard_us = now_us;
                if receipt.times.inject_start_us.is_some() {
                    sent.inject_start_us = receipt.times.inject_start_us;
                }
                gone.insert(outcome_key(&sent.name));
                // The user's no stands for the task: the step is not asked about again on the
                // next tick, nor under another name.
                if sent.consequential && ledger::not_agreed(receipt.reason) {
                    let target = sent.target.clone();
                    let entry = self.ledger.entry(&sent.name);
                    entry.standing = Standing::Refused;
                    entry.target = Some(target);
                }
                if receipt.status == ReceiptStatus::Applied {
                    sent.applied_us = Some(now_us);
                }
                // The gate saw a frame the engine has not yet: what the decision rested on is
                // read again from that one.
                if receipt.reason == Some(ra_protocol::Reason::EvidenceChanged) {
                    let stale = sent.evidence.clone();
                    let hit = |rect: &Rect| stale.iter().any(|place| overlaps(place, rect));
                    (self.world.facts)
                        .invalidate(HashSet::new(), |fact| fact.rects.iter().any(hit));
                }
                // What is down is what the shell says.
                self.held.retain(|down| receipt.held.contains(&down.key));
                for key in receipt.held {
                    if !self.held.iter().any(|down| down.key == key) {
                        self.held.push(Down {
                            key,
                            since_us: now_us,
                            told_us: Some(now_us),
                        });
                    }
                }
            }
            Input::Settled(settled) => {
                if let Some(sent) = self
                    .world
                    .sent
                    .iter_mut()
                    .find(|sent| sent.id == settled.action_id)
                {
                    sent.settled_us = Some(settled.settled_us);
                    gone.insert(outcome_key(&sent.name));
                }
            }
            Input::Ocr(result) => {
                let Some(taken_us) = self.world.ocr.came(result.request_id) else {
                    return;
                };
                let mut asked = std::mem::take(&mut self.world.ocr.pending);
                for region in result.regions {
                    let key = format!("text@{}", rect_key(&region.rect));
                    // Another picture stands there since.
                    let Some(pending) = asked.remove(&key) else {
                        continue;
                    };
                    let lines = Value::Array(
                        region
                            .lines
                            .iter()
                            .map(|line| {
                                json!({
                                    "text": line.text,
                                    "rect": [line.rect.x, line.rect.y, line.rect.w, line.rect.h],
                                    "confidence": line.confidence,
                                })
                            })
                            .collect(),
                    );
                    if let Some(crop) = pending.crop {
                        self.world.ocr.keep(crop, &pending.rect, lines.clone());
                    }
                    self.world.ocr.keep_last(&key, lines.clone(), taken_us);
                    // The place changed since: it says what was there, not what is.
                    if pending.stale {
                        continue;
                    }
                    let fact = facts::Fact {
                        value: text_answer(&lines),
                        sources: vec![Source::Ocr],
                        frame: result.frame_id,
                        observed_us: now_us,
                        rects: vec![pending.rect],
                        depends: Vec::new(),
                        doubtful: false,
                    };
                    // What was made while it was pending goes now; the fact itself stays.
                    self.world
                        .facts
                        .invalidate(HashSet::from([key.clone()]), |_| false);
                    self.world.facts.put(key, fact);
                }
                self.unreadable(asked, "it was not read", gone);
            }
            Input::OcrFailed(failed) => {
                if self.world.ocr.came(failed.request_id).is_none() {
                    return;
                }
                let asked = std::mem::take(&mut self.world.ocr.pending);
                self.unreadable(asked, &failed.reason, gone);
            }
        }
    }

    /// These places have no text to tell until they change. One that has changed since it was asked
    /// for may be read now.
    fn unreadable(
        &mut self,
        asked: HashMap<String, PendingRead>,
        why: &str,
        gone: &mut HashSet<String>,
    ) {
        for (key, pending) in asked {
            if !pending.stale {
                let failed = (pending.rect, why.to_string());
                self.world.ocr.failed.insert(key.clone(), failed);
                gone.insert(key);
            }
        }
    }

    fn frame(&mut self, frame: Frame, jpeg: Bytes, gone: &mut HashSet<String>) {
        let previous = self.world.frame.take();
        let [width, height] = frame.geometry.image.map(f64::from);
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            w: width,
            h: height,
        };
        let changed: Vec<Rect> = match &frame.changed {
            ra_protocol::Changed::Rects { rects } => rects.clone(),
            ra_protocol::Changed::Everything {} => vec![whole],
            ra_protocol::Changed::Nothing {} => Vec::new(),
        };
        let geometry_changed = previous
            .as_ref()
            .is_some_and(|seen| seen.meta.geometry != frame.geometry);
        let window_changed = previous
            .as_ref()
            .is_some_and(|seen| window(&seen.meta) != window(&frame));
        let everything = matches!(frame.changed, ra_protocol::Changed::Everything {});
        if let Some(front) = &frame.frontmost
            && self.policy.is_some()
            && !self.apps.contains(&front.pid)
        {
            // One action that opens an app opens one.
            let opened = self.world.sent.iter_mut().find(|sent| {
                sent.opens
                    && (sent.inject_start_us).is_some_and(|start| {
                        (start..=start + OPENS_WITHIN_US).contains(&frame.captured_us)
                    })
            });
            if self.apps.is_empty() || opened.is_some() {
                self.apps.push(front.pid);
            }
            if let Some(sent) = opened {
                sent.opens = false;
            }
        }
        let controls_changed = previous.as_ref().is_none_or(|seen| {
            match (seen.meta.fresh_elements(), frame.fresh_elements()) {
                (Some(then), Some(now)) => !then.read_as(now),
                (then, now) => then.is_some() != now.is_some(),
            }
        });
        gone.insert(FRAME.to_string());
        if controls_changed {
            gone.insert(CONTROLS.to_string());
        }
        let elsewhere = previous.is_none() || geometry_changed || window_changed;
        if elsewhere || everything {
            self.world.facts.clear();
        }
        if elsewhere {
            // Nothing read before can be placed on this picture.
            self.world.ocr.elsewhere();
        } else if !changed.is_empty() {
            let hit = |rect: &Rect| changed.iter().any(|change| overlaps(change, rect));
            self.world
                .facts
                .invalidate(HashSet::new(), |fact| fact.rects.iter().any(hit));
            for pending in self.world.ocr.pending.values_mut() {
                if hit(&pending.rect) {
                    pending.stale = true;
                }
            }
            self.world.ocr.failed.retain(|_, (rect, _)| !hit(rect));
        }
        self.rounds.frame(frame.captured_us, &frame.changed);
        let jpeg = match (&previous, jpeg.is_empty()) {
            (Some(seen), true) => seen.jpeg.clone(),
            _ => jpeg,
        };
        let picture = match (&previous, frame.changed == ra_protocol::Changed::Nothing {}) {
            (Some(seen), true) => seen.picture.clone(),
            _ => None,
        };
        let late_us = self.world.now_us.saturating_sub(frame.captured_us);
        self.world.frame = Some(Seen {
            late_us,
            meta: frame,
            jpeg,
            picture,
        });
    }

    /// Effects that did not show in time, and keys held too long: what time alone decides.
    fn watch_time(&mut self, now_us: Micros, out: &mut Vec<Output>) {
        for sent in &mut self.world.sent {
            sent.effect_missed |= sent.consequential
                && !sent.effect_seen
                && (sent.applied_us).is_some_and(|at| now_us > at + sent.effect_ms * 1000);
        }
        let most_us = Micros::from(MOST_HOLD_MS) * 1000;
        if self
            .held
            .iter()
            .any(|down| now_us > down.since_us + most_us)
        {
            self.let_go("held too long", now_us, out);
        }
    }

    /// Lets go of every key and button.
    fn let_go(&mut self, why: &str, now_us: Micros, out: &mut Vec<Output>) {
        self.held.clear();
        let Some(basis) = self.world.frame.as_ref().map(|seen| seen.meta.clone()) else {
            return;
        };
        let read = act::Read {
            action: Action::ReleaseAll {},
            evidence: Vec::new(),
            line: format!("release ({why})"),
        };
        let expires_us = now_us + DECISION_MS * 1000;
        self.send(
            "release-held".into(),
            read,
            basis.frame_id,
            expires_us,
            None,
            now_us,
            out,
        );
    }

    /// Runs the policy's tick once, and checks and sends what it decided. Returns the tick's
    /// part of the step's record.
    fn tick(&mut self, now_us: Micros, failed: Option<Failure>, out: &mut Vec<Output>) -> Value {
        if self.on_hold || self.done {
            return Value::Null;
        }
        let Some(policy) = self.policy.as_mut() else {
            return Value::Null;
        };
        let limits = self.settings.limits();
        // What a tick that runs out of time or memory, or whose process ends, has left with
        // the host by then is taken back: a replay does not run such a tick at all.
        let before = (
            self.world.facts.clone(),
            self.world.tracks.clone(),
            self.world.templates.keys().cloned().collect::<HashSet<_>>(),
        );
        let world = std::mem::replace(&mut self.world, World::new(0, self.replay, 0));
        let host = TickHost::new(world, limits.queries);
        // Told to whoever looks on, and in no record: it is the computer's, not the policy's.
        let began = std::time::Instant::now();
        let (host, result) = match failed {
            // A replay does not run again a tick that ran out of time or memory, or whose
            // process ended: whether it does depends on the machine, not on the policy.
            Some(failure) => {
                // A process started again begins from the policy's text, as this does.
                if matches!(failure, Failure::Stopped(_))
                    && let Ok(fresh) =
                        QuickJs::<TickHost>::load(&policy.tools, &policy.source, limits)
                {
                    policy.evaluator = Box::new(fresh);
                }
                (host, Err(failure))
            }
            None => policy.evaluator.call("tick", &self.state.to_string(), host),
        };
        let took_us = began.elapsed().as_micros() as Micros;
        self.world = host.world;
        let log = host.log;
        let failed = match &result {
            Err(Failure::Timeout) => "timeout",
            Err(Failure::Memory) => "memory",
            Err(Failure::Stopped(_)) => "stopped",
            _ => "error",
        };
        if matches!(
            result,
            Err(Failure::Timeout | Failure::Memory | Failure::Stopped(_))
        ) {
            let (facts, tracks, templates) = before;
            self.world.facts = facts;
            self.world.tracks = tracks;
            self.world
                .templates
                .retain(|name, _| templates.contains(name));
        }
        let result = result
            .map_err(|failure| failure.to_string())
            .and_then(|json| decided(&json));
        self.ticked.push_back(Ticked {
            at_us: now_us,
            took_us,
            lost: result.as_ref().err().cloned(),
        });
        if self.ticked.len() > TICKS_KEPT {
            self.ticked.pop_front();
        }
        let decided = match result {
            Ok(decided) => decided,
            Err(why) => {
                self.failed(Some(why.clone()), now_us, out);
                if let Some(seen) = &self.world.frame {
                    (self.rounds).lost(seen.meta.captured_us, &seen.jpeg, &self.state);
                }
                return json!({"failed": failed, "why": why});
            }
        };
        self.state = decided.state;
        if let Some(score) = decided.score {
            self.score = Some(score);
            let turn = self.turns.last_mut().expect("a policy that ticks");
            turn.began.get_or_insert(score);
            turn.best = Some(turn.best.map_or(score, |best| best.max(score)));
        }
        if let Some(text) = decided.say {
            self.say(text, &log.keys, now_us, out);
        }
        self.shown = decided.show.or(self.shown.take());
        let given = out.len();
        // What shows that a step happened is read before the next one is sent.
        let mut wanted = log.ocr;
        let effects = self.see_effects(&mut wanted);
        self.failed(effects.err(), now_us, out);
        for spec in &decided.act {
            self.dispatch(spec, now_us, out);
        }
        self.ask_text(wanted, out);
        self.count_rounds(decided.score, decided.over, given, &log.keys, now_us, out);
        if let Some(text) = decided.done {
            self.done = true;
            if !self.held.is_empty() {
                self.let_go("done", now_us, out);
            }
            self.did = Some(text.clone());
            out.push(Output::Done(text));
        }
        // Many a tick only sees that the frame is the one it has had.
        let facts = &self.world.facts;
        let saw = |key: &String| facts.get(key).is_some_and(|fact| !fact.rects.is_empty());
        let read = json!({"read": log.keys});
        if log.keys.iter().any(saw) {
            self.read = log.keys;
        }
        read
    }

    /// The time since the last call was the policy's, unless it was held or its work was done.
    fn count_time(&mut self, now_us: Micros) {
        if let Some(turn) = self.turns.last_mut()
            && !self.on_hold
            && !self.done
        {
            turn.ran_us += now_us.saturating_sub(self.counted_us);
        }
        self.counted_us = now_us;
    }

    /// What the tick held and gave, from output `given` on, is kept for the end of the round; and
    /// a round that is over now is told to whoever looks on.
    fn count_rounds(
        &mut self,
        score: Option<f64>,
        over: Option<String>,
        given: usize,
        read: &BTreeSet<String>,
        now_us: Micros,
        out: &mut Vec<Output>,
    ) {
        let acts = out[given..].iter().filter_map(|output| match output {
            Output::Act(act) => Some((act.action_id.clone(), act.line.clone(), now_us)),
            _ => None,
        });
        if let Some(seen) = &self.world.frame {
            let captured_us = seen.meta.captured_us;
            (self.rounds).ticked(captured_us, &seen.jpeg, &self.state, acts.collect());
        }
        let (revision, sent) = (self.revision(), &self.world.sent);
        let by = (revision, self.same_as);
        let ended = (self.rounds).score(score, over.as_deref(), by, now_us, sent);
        if let (true, Some(why)) = (ended, over) {
            let round = self.rounds.over.back().and_then(|round| round.score);
            let score = round.map_or(String::new(), |score| format!(", score {score}"));
            let nth = self.rounds.ended;
            self.say(
                format!("round {nth} is over: {why}{score}"),
                read,
                now_us,
                out,
            );
        }
    }

    /// The frame a tick had, and the part of it that holds all it read there.
    fn saw(&self, read: &BTreeSet<String>) -> Option<Saw> {
        let facts = read.iter().filter_map(|key| self.world.facts.get(key));
        let rects = facts.flat_map(|fact| fact.rects.iter().copied());
        let part = rects.reduce(around)?;
        let jpeg = self.world.frame.as_ref()?.jpeg.clone();
        Some(Saw { jpeg, part })
    }

    /// The policy's words: new ones go out, the same again under one revision are counted.
    fn say(
        &mut self,
        text: String,
        read: &BTreeSet<String>,
        now_us: Micros,
        out: &mut Vec<Output>,
    ) {
        let text: String = text.chars().take(MOST_SAID).collect();
        let revision = self.revision();
        let before = (self.said.iter_mut())
            .find(|words| words.revision == revision && words.said.text == text);
        if let Some(words) = before {
            words.said.times += 1;
            words.last_us = now_us;
            return;
        }
        let saw = self.saw(read);
        self.said.push_back(Words {
            revision,
            said: Said {
                text: text.clone(),
                times: 1,
                at_us: now_us,
                saw,
            },
            last_us: now_us,
        });
        if self.said.len() > TOLD_KEPT {
            self.said.pop_front();
        }
        out.push(Output::Said(text));
    }

    /// Keeps count of the ticks that come to nothing: `why` this one did, or `None` when it was
    /// a tick like any other.
    fn failed(&mut self, why: Option<String>, now_us: Micros, out: &mut Vec<Output>) {
        let Some(why) = why else {
            let over = (self.failing.as_ref())
                .is_some_and(|failing| now_us >= failing.last_us + WORKS_AGAIN_US);
            if over && self.failing.take().is_some_and(|failing| failing.told) {
                out.push(Output::Failing(None));
            }
            return;
        };
        let failing = self.failing.get_or_insert(Failures {
            fact: Failing {
                why: String::new(),
                times: 0,
                since_us: now_us,
            },
            last_us: now_us,
            told: false,
        });
        failing.fact.why = why;
        failing.fact.times += 1;
        failing.last_us = now_us;
        if failing.fact.times == 2 {
            failing.told = true;
            out.push(Output::Failing(Some(failing.fact.why.clone())));
        }
    }

    /// Looks for the effects still awaited, with the policy's facts that show them. An error is
    /// of a fact that cannot be read. `wanted` takes the text those facts need read.
    fn see_effects(&mut self, wanted: &mut Vec<(String, Rect, Option<u64>)>) -> Result<(), String> {
        // An effect that did not show in time is still looked for: when it shows, late, the
        // step happened and is not in doubt any more.
        let mut effects: Vec<String> = (self.world.sent.iter())
            .filter(|sent| sent.consequential && sent.posted() && !sent.effect_seen)
            .filter_map(|sent| sent.effect.clone())
            .collect();
        effects.dedup();
        let Some(policy) = self.policy.as_mut().filter(|_| !effects.is_empty()) else {
            return Ok(());
        };
        let limits = self.settings.limits();
        let world = std::mem::replace(&mut self.world, World::new(0, self.replay, 0));
        let host = TickHost::new(world, limits.queries);
        let (host, read) = policy
            .evaluator
            .call("__facts", &json!(effects).to_string(), host);
        self.world = host.world;
        wanted.extend(host.log.ocr);
        let values: Value = read
            .map_err(|failure| failure.to_string())
            .and_then(|json| serde_json::from_str(&json).map_err(|error| error.to_string()))
            .map_err(|why| format!("the facts of its effects: {why}"))?;
        let truthy = |value: &Value| {
            !matches!(value, Value::Null | Value::Bool(false))
                && value != &json!(0)
                && value != &json!("")
        };
        for name in effects {
            // An effect read from a place with two answers, or none, is not seen: a page can
            // write the words a policy waits for.
            let doubtful =
                (self.world.facts.get(&derived_key(&name))).is_none_or(|fact| fact.doubtful);
            if !truthy(&values[&name]) || doubtful {
                continue;
            }
            for sent in &mut self.world.sent {
                if sent.effect.as_deref() == Some(name.as_str())
                    && sent.posted()
                    && !sent.effect_seen
                {
                    sent.effect_seen = true;
                    let entry = self.ledger.entry(&sent.name);
                    entry.standing = Standing::Happened;
                    entry.target = Some(sent.target.clone());
                }
            }
        }
        Ok(())
    }

    /// Sends one action the policy asked for, or notes why not.
    fn dispatch(&mut self, spec: &Value, now_us: Micros, out: &mut Vec<Output>) {
        let Some(frame) = self.world.frame.clone() else {
            return;
        };
        let name = match action_name(spec) {
            Ok(name) => name,
            Err(why) => return self.refuse("an action", "", why, now_us),
        };
        let mut read = match act::read(spec, &frame, MOST_HOLD_MS) {
            Ok(read) => read,
            Err(why) => return self.refuse(&name, "", why, now_us),
        };
        if self.stays_down(&read.action, now_us) {
            return;
        }
        let consequence = self
            .now(&name, now_us)
            .and_then(|()| self.rests_on(spec, &mut read.evidence))
            .and_then(|()| self.consequence(spec, &name, &read));
        let consequence = match consequence {
            Ok(consequence) => consequence,
            Err(why) => return self.refuse(&name, &read.line, why, now_us),
        };
        let expires_ms = spec["expires_ms"]
            .as_u64()
            .unwrap_or(DECISION_MS)
            .clamp(50, 10_000);
        self.send(
            name,
            read,
            frame.meta.frame_id,
            // From now: a screen at rest sends no new frame. How late this one came counts.
            (now_us + expires_ms * 1000).saturating_sub(frame.late_us),
            Some(consequence),
            now_us,
            out,
        );
    }

    /// The policy asks for keys it holds down already: they stay down for three seconds more.
    /// Whether that is all there is to do, the gate having heard of it a moment ago.
    fn stays_down(&mut self, action: &Action, now_us: Micros) -> bool {
        let (Action::KeyDown { keys } | Action::HoldKey { keys, .. }) = action else {
            return false;
        };
        let mut heard = 0;
        for down in (self.held.iter_mut()).filter(|down| keys.contains(&down.key)) {
            down.since_us = now_us;
            heard += usize::from((down.told_us).is_some_and(|at| now_us < at + TELL_AGAIN_US));
        }
        heard == keys.len()
    }

    /// An action the policy asked for is not sent. Asked for again on the next frames, it is one
    /// fact with a count.
    fn refuse(&mut self, name: &str, line: &str, why: String, now_us: Micros) {
        self.refused.push(format!("{name}: {why}"));
        let line = match line {
            "" => name.to_string(),
            line => format!("{name}: {line}"),
        };
        let mut acted = Acted {
            line,
            status: "not sent".into(),
            reason: Some(why),
            times: 1,
            at_us: now_us,
        };
        let same = (self.not_sent.iter())
            .position(|known| known.line == acted.line && known.reason == acted.reason);
        if let Some(known) = same.and_then(|at| self.not_sent.remove(at)) {
            acted.times += known.times;
        }
        self.not_sent.push_back(acted);
        if self.not_sent.len() > TOLD_KEPT {
            self.not_sent.pop_front();
        }
    }

    /// Whether an action of this name may be sent now.
    fn now(&mut self, name: &str, now_us: Micros) -> Result<(), String> {
        while (self.recent.front()).is_some_and(|at| now_us.saturating_sub(*at) >= 1_000_000) {
            self.recent.pop_front();
        }
        let most = self.settings.actions_per_second;
        if self.recent.len() as u32 >= most {
            return Err(format!("over {most} actions a second"));
        }
        if self.world.latest(name).is_some_and(|sent| !sent.over()) {
            return Err(format!("the last {name} has no result yet"));
        }
        Ok(())
    }

    /// Adds what the facts the action names as its evidence were read from.
    fn rests_on(&self, spec: &Value, evidence: &mut Vec<Evidence>) -> Result<(), String> {
        for fact in spec["evidence"].as_array().into_iter().flatten() {
            let name = fact.as_str().ok_or_else(|| {
                format!("it names {fact} as evidence, which is not a fact's name")
            })?;
            let known = self.world.facts.get(&derived_key(name)).ok_or_else(|| {
                format!("it names fact_{name} as evidence, but the tick did not read it")
            })?;
            for rect in &known.rects {
                let unchanged = Evidence::Unchanged { rect: *rect };
                if !evidence.contains(&unchanged) {
                    evidence.push(unchanged);
                }
            }
        }
        Ok(())
    }

    /// What stands behind the action: for one that must not happen twice, its transaction and
    /// what the user is asked, or why it may not be done now.
    fn consequence(
        &mut self,
        spec: &Value,
        name: &str,
        read: &act::Read,
    ) -> Result<Consequence, String> {
        let effect = spec["effect"].as_str().map(str::to_string);
        let effect_ms = spec["effect_ms"].as_u64().unwrap_or(EFFECT_MS);
        let opens = spec["opens"] == json!(true);
        if spec["consequential"] != json!(true) {
            return Ok(Consequence {
                effect,
                effect_ms,
                opens,
                ..Consequence::default()
            });
        }
        if (self.world.sent.iter()).any(|sent| sent.consequential && sent.outstanding()) {
            return Err("another consequential action is under way".into());
        }
        if self.uncertain() {
            return Err("an earlier consequential action may have happened".into());
        }
        if spec["evidence"].as_array().is_none_or(Vec::is_empty) {
            return Err(
                "it is consequential and names no evidence: the facts its decision rests on".into(),
            );
        }
        // A page can write "was 49,000" beside the price: a reading with two answers, or with
        // none, is nothing to buy on.
        let doubtful = (spec["evidence"].as_array().into_iter().flatten())
            .filter_map(Value::as_str)
            .find(|fact| {
                (self.world.facts.get(&derived_key(fact))).is_some_and(|fact| fact.doubtful)
            });
        if let Some(fact) = doubtful {
            return Err(format!(
                "it is consequential and fact_{fact} is in doubt: a question it was read from has no answer, or more than one"
            ));
        }
        if effect.is_none() {
            return Err(
                "it is consequential and names no effect: the fact that shows it worked".into(),
            );
        }
        let question = spec["confirm"].as_str();
        let asked = question.map_or(0, |text| text.chars().count());
        if asked > MOST_ASKED {
            return Err(format!(
                "its question has {asked} characters: the user is asked at most {MOST_ASKED}"
            ));
        }
        // Posted whole, with no look at the screen between its clicks or presses: the second
        // would land on whatever the first one brought.
        if matches!(
            read.action,
            Action::Click { count: 2.., .. } | Action::Key { repeat: 2.., .. }
        ) {
            return Err(
                "it is consequential and clicks or presses more than once: it is one click or one press of a key"
                    .into(),
            );
        }
        let target = Target::of(read);
        let same = |entry: &ledger::Entry| entry.target.as_ref().is_some_and(|at| at.same(&target));
        let said_no = self.ledger.entries.iter().find(|(known, entry)| {
            entry.standing == Standing::Refused && (*known == name || same(entry))
        });
        if let Some((known, entry)) = said_no {
            let id = &entry.id;
            return Err(format!(
                "the user said no to {known} ({id}), or did not answer"
            ));
        }
        if let Some((ran, id)) = self.unconfirmed(name, &target) {
            return Err(format!(
                "{ran} ({id}) ran and may have happened: its effect has not shown, and it is not done again until it shows"
            ));
        }
        let entry = self.ledger.entry(name).clone();
        if entry.standing == Standing::Happened {
            return Err(format!("it happened already ({})", entry.id));
        }
        let question = match question {
            Some(text) => text.to_string(),
            None => format!("Let the policy do \"{name}\": {}?", read.line),
        };
        // Another step that happened on the same thing: the user is told this is a second one,
        // whatever the policy calls it, and first, where a long question cannot hide it.
        let before = self.ledger.entries.iter().find(|(known, entry)| {
            *known != name && entry.standing == Standing::Happened && same(entry)
        });
        Ok(Consequence {
            transaction: Some(entry.id),
            effect,
            effect_ms,
            confirm: Some(match before {
                Some((known, _)) => {
                    format!("The policy already did \"{known}\" here. {question}")
                }
                None => question,
            }),
            opens,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn send(
        &mut self,
        name: String,
        read: act::Read,
        basis_frame: FrameId,
        expires_us: Micros,
        consequence: Option<Consequence>,
        now_us: Micros,
        out: &mut Vec<Output>,
    ) {
        let Consequence {
            transaction,
            effect,
            effect_ms,
            confirm,
            opens,
        } = consequence.unwrap_or_default();
        self.next_action += 1;
        self.recent.push_back(now_us);
        let is_down = |key: &String| self.held.iter().any(|down| down.key == *key);
        let again = matches!(&read.action, Action::KeyDown { keys } if keys.iter().all(is_down));
        for down in &mut self.held {
            match &read.action {
                Action::KeyDown { keys } | Action::HoldKey { keys, .. }
                    if keys.contains(&down.key) =>
                {
                    down.told_us = Some(now_us);
                }
                Action::KeyUp { keys } if keys.contains(&down.key) => down.told_us = None,
                Action::ReleaseAll {} => down.told_us = None,
                _ => {}
            }
        }
        let action_id = format!("p{}-{}", self.generation, self.next_action);
        let target = Target::of(&read);
        let act::Read {
            action,
            evidence,
            line,
        } = read;
        let consequential = transaction.is_some();
        self.world.sent.push(Sent {
            id: action_id.clone(),
            name: name.clone(),
            line: line.clone(),
            consequential,
            transaction: transaction.clone(),
            target,
            evidence: (evidence.iter())
                .filter_map(|evidence| match evidence {
                    Evidence::Unchanged { rect } => Some(*rect),
                    Evidence::Control { .. } => None,
                })
                .collect(),
            status: None,
            reason: None,
            detail: None,
            decided_on_us: (self.world.frame.as_ref())
                .filter(|seen| seen.meta.frame_id == basis_frame)
                .map(|seen| seen.meta.captured_us),
            inject_start_us: None,
            settled_us: None,
            applied_us: None,
            heard_us: now_us,
            effect,
            effect_ms,
            effect_seen: false,
            effect_missed: false,
            opens,
        });
        // The app in front when it is the policy's, else the policy's: the gate refuses.
        let front = self.world.front().filter(|front| self.apps.contains(front));
        let process = front.or(self.apps.last().copied());
        out.push(Output::Act(PolicyAct {
            action_id,
            line: format!("{name}: {line}"),
            name,
            basis_frame,
            action,
            guard: Guard {
                revision: self.revision(),
                transaction,
                process,
                expires_us,
                evidence,
            },
            consequential,
            confirm,
            again,
        }));
    }

    /// Asks the shell, in one request, for the text the tick wanted that has no fact, once it
    /// has answered the last one: a tick after that wants again what is still wanted.
    fn ask_text(&mut self, wanted: Vec<(String, Rect, Option<u64>)>, out: &mut Vec<Output>) {
        let Some(seen) = self.world.frame.as_ref() else {
            return;
        };
        if self.world.ocr.under_way.is_some() {
            return;
        }
        let (frame_id, taken_us) = (seen.meta.frame_id, seen.meta.captured_us);
        let mut asked: Vec<(String, Rect, Option<u64>)> = Vec::new();
        for (key, rect, crop) in wanted {
            if self.world.facts.get(&key).is_some() || asked.iter().any(|(k, ..)| *k == key) {
                continue;
            }
            asked.push((key, rect, crop));
        }
        if asked.is_empty() {
            return;
        }
        self.world.ocr.next_request += 1;
        let request_id = self.world.ocr.next_request;
        self.world.ocr.under_way = Some((request_id, taken_us));
        let rects = asked.iter().map(|(_, rect, _)| *rect).collect();
        for (key, rect, crop) in asked {
            self.world.ocr.pending.insert(
                key,
                PendingRead {
                    rect,
                    crop,
                    stale: false,
                },
            );
        }
        out.push(Output::Ocr(Ocr {
            request_id,
            frame_id,
            rects,
        }));
    }
}

/// The window a frame shows in front: its app's process and its id.
fn window(frame: &Frame) -> Option<(i64, u32)> {
    let front = frame.frontmost.as_ref()?;
    Some((front.pid, front.window.as_ref()?.id))
}

fn action_name(spec: &Value) -> Result<String, String> {
    spec["name"]
        .as_str()
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("an action has a name: {spec}"))
}

fn parse_state(made: Result<String, String>) -> Result<Value, String> {
    let json = made?;
    if json.len() > MOST_STATE {
        return Err(format!(
            "the state is {} bytes; at most {MOST_STATE}",
            json.len()
        ));
    }
    serde_json::from_str(&json).map_err(|error| error.to_string())
}

/// A tick's result, read.
fn decided(result: &str) -> Result<Decided, String> {
    let result: Value = serde_json::from_str(result).map_err(|error| error.to_string())?;
    let Value::Object(mut fields) = result else {
        return Err("no object {state, act, say, show, score, over, done}".into());
    };
    let mut take = |field: &str| fields.remove(field).unwrap_or(Value::Null);
    let state = take("state");
    let act = match take("act") {
        Value::Array(act) => act,
        Value::Null => Vec::new(),
        _ => return Err("act that is not a list".into()),
    };
    let words = |value: Value| match value {
        Value::Null | Value::Bool(false) => None,
        Value::String(text) => Some(text).filter(|text| !text.is_empty()),
        other => Some(other.to_string()),
    };
    let (say, over, done) = (words(take("say")), words(take("over")), words(take("done")));
    let show = words(take("show")).map(|text| shows::line(&text));
    let score = match take("score") {
        Value::Null => None,
        score => Some(score.as_f64().ok_or("a score that is not a number")?),
    };
    if let Some(field) = fields.keys().next() {
        return Err(format!(
            "an unknown field {field}: a tick returns {{state, act, say, show, score, over, done}}"
        ));
    }
    if state.is_null() {
        return Err("no state".into());
    }
    let size = state.to_string().len();
    if size > MOST_STATE {
        return Err(format!("a state of {size} bytes; at most {MOST_STATE}"));
    }
    Ok(Decided {
        state,
        act,
        say,
        score,
        show,
        over,
        done,
    })
}

fn parse_perceive(json: &str) -> Result<Perceive, String> {
    let value: Value = serde_json::from_str(json).map_err(|error| error.to_string())?;
    let mode: PerceiveMode = serde_json::from_value(value["mode"].clone())
        .map_err(|_| "perceive() returns {mode: \"normal\" | \"motion\", max_fps, elements}")?;
    let elements: ElementsWhen = match &value["elements"] {
        Value::Null => ElementsWhen::OnChange,
        elements => serde_json::from_value(elements.clone())
            .map_err(|_| "perceive().elements is \"on_change\", \"every_frame\" or \"off\"")?,
    };
    let max_fps = value["max_fps"].as_f64().unwrap_or(30.0).clamp(1.0, 60.0);
    Ok(Perceive {
        mode,
        max_fps,
        elements,
    })
}

fn input_record(input: &Input) -> Value {
    match input {
        Input::Frame { frame, .. } => json!({"frame": frame}),
        Input::Receipt(receipt) => json!({"receipt": receipt}),
        Input::Settled(settled) => json!({"settled": settled}),
        Input::Ocr(result) => json!({"ocr": result}),
        Input::OcrFailed(failed) => json!({"ocr_failed": failed}),
    }
}

fn output_record(output: &Output) -> Value {
    match output {
        Output::Act(act) => json!({"act": act}),
        Output::Ocr(ocr) => json!({"ocr": ocr}),
        Output::Said(text) => json!({"said": text}),
        Output::Done(text) => json!({"done": text}),
        Output::Failing(why) => json!({"failing": why}),
        Output::Cancel(ids) => json!({"cancel": ids}),
    }
}
