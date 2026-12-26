//! A policy ([`crate::round::Policy`]): a step that goes on, of whoever gave it. A session has
//! one at a time.
//!
//! Its engine steps on every frame, on every result of its actions and ten times a second, off the
//! session's thread; what it decides goes the way every action goes (`alone.rs`). Nothing here asks
//! a model: whoever gave it looks on, and is told facts ([`Running`]). It acts by the right to act
//! of the agent it is of, and only while that holds it, the task runs and the screen is seen. A
//! pause, and new words of the user's, hold it until its owner has said how it goes on; what ends
//! its owner's turn, or the task, ends it.
//!
//! An agent with a model has no policy of its own: `policy TEXT` puts the built-in writer in its
//! place (`policy/writer.rs`). What the user is asked about it, before and after, is in
//! `policy/questions.rs`.

mod questions;
mod writer;

pub(super) use writer::ACTOR;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use ra_model::Model;
use ra_policy::kept::{self, Kept};
use ra_policy::tools;
use ra_policy::{
    Candidate, Change, Engine, Input, Ledger, Output, Over, PolicyAct, Reel, Shows, Stands, Stepped,
};
use ra_protocol::{
    Action, Cancel, CancelTarget, CoreMessage, ElementsWhen, FrameId, Geometry, Micros, Perceive,
    PerceiveMode, Reason, Receipt, ReceiptStatus, ShellMessage, Times,
};
use ra_words::{Wording, say};
use serde_json::{Value, json};
use tokio::time::Instant;

use super::action::alone::{Alone, By, Unsent};
use super::action::effect::Screen;
use super::action::locate::{Basis as LocateBasis, Locate, for_a_target};
use super::task::breaks::Break;
use super::task::operations;
use super::{Cmd, Inner, Run, Session, Stamps, TaskState, Timer, What};
use crate::config::{Config, PolicyConfig};
use crate::cx::Work;
use crate::locate::{Found, Want};
use crate::policies;
use crate::progress::{PolicyEvent, Step};
use crate::round::{Acted, Failing, KeptPolicy, Line, Policy, Running, Said, Tool, Tried};
use crate::study::{Played, Recorded};

/// The engine steps at least this often while a policy acts: what it waits for, and how long it
/// holds a key, are decided by time alone.
const STEP_EVERY: Duration = Duration::from_millis(100);
/// How many frames' times are kept for the actions decided on them.
const FRAMES_KEPT: usize = 64;
/// The user is told no more often how it stands.
const SHOWN_EVERY: Duration = Duration::from_secs(1);
/// How a model writes a policy and looks on at it: the list of tools comes in the place of
/// [`TOOLS`], and after [`ANSWER`] is how the built-in writer answers.
const WRITING: &str = include_str!("../policies.md");
const TOOLS: &str = "{tools}";
const POLICIES: &str = "{policies}";
/// What that is in an older file of the user's own.
const POLICIES_BEFORE: &str = "{programs}";
const ANSWER: &str = "{answer}\n";

/// The policies of a session.
#[derive(Default)]
pub(super) struct Policies {
    slot: Option<Slot>,
    /// How many engines there were: each has a number of its own.
    engines: u64,
    trial: Option<Trial>,
    /// `policy TEXT`: the agent that wrote it and what it asked for, until the writer begins.
    asked: Option<(usize, String)>,
    writer: Option<writer::Writer>,
    /// What was asked for, and why its writer left, until the agent that goes on is told.
    left: Option<(String, String)>,
    /// How a policy is written, without the tools.
    writing: String,
    /// Those of earlier times as each agent was told them last, each with the name it is kept by.
    earlier: HashMap<usize, Vec<(String, KeptPolicy)>>,
    /// What the user is asked.
    asks: questions::Asks,
}

/// A change that whoever has a policy gave.
struct Trial {
    agent: usize,
    /// `None` while it is tried.
    change: Option<Change>,
    /// The name of the kept policy that it is.
    from: Option<String>,
    /// Why it was made, in the words of whoever did.
    why: String,
}

/// One policy, and what is left of it once it is over.
struct Slot {
    /// Whose it is: by its right to act it acts.
    agent: usize,
    /// What it was asked for, and who writes it: a model, or the title of a team.
    wanted: String,
    by: String,
    /// The task it works for; `None` for the Live agent's own.
    task: Option<u64>,
    engine: At,
    /// The engine's number.
    generation: u64,
    /// When it started, on the shell's clock.
    started_us: Micros,
    /// What it was given and did, for whoever writes the policy.
    reel: Option<Reel>,
    /// The source of each revision that was in.
    sources: BTreeMap<u64, String>,
    /// What came for the engine and it has not had.
    queued: Vec<Input>,
    /// The frames it may have decided on.
    frames: VecDeque<Basis>,
    last_step: Option<Instant>,
    /// The name of the kept policy that it began from.
    from: Option<String>,
    /// The revision that acts, which version that is for the user, and the number of the last change
    /// that was tried.
    revision: u64,
    version: u64,
    tried: u64,
    /// How many rounds were over when they were counted last.
    ended: u64,
    /// The last ones, as whoever looks at the recording is told of them.
    played: Vec<Played>,
    /// How it stands as the user was told it last, and when.
    shown: Option<(Shows, Instant)>,
    installed: bool,
    /// Nothing is done until its owner says so.
    held: bool,
    /// Why it is over, and how long it ran.
    over: Option<(String, Duration)>,
    /// Whoever goes on after its end knows of it.
    told: bool,
    /// The work it was given for, or let go on for: none of its actions goes for another.
    work: Work,
    since: Option<Instant>,
    acts: u64,
    /// When its owner's last round began, on the shell's clock.
    seen_us: Micros,
    /// Something its owner may want to hear before the next look came since.
    news: bool,
    /// The last thing its owner gave it did not go in.
    refused: bool,
    /// Its owner's round begins as soon as the engine is back.
    looked_for: bool,
    /// It asked for the screen to be captured its own way (`perceive`).
    perceives: bool,
}

/// Where a policy's engine is.
enum At {
    Home(Box<Engine>),
    /// On the worker, at a step or a trial.
    Away,
    /// The policy is over: where it stood, and what must not happen twice in its task.
    Closed(Box<(Stands, Ledger)>),
}

/// A frame given to the engine: what an action decided on it is recorded and shown with.
#[derive(Clone, Copy)]
struct Basis {
    id: FrameId,
    captured_us: Micros,
    sent_us: Micros,
    received: Instant,
    geometry: Geometry,
}

/// What comes back from the worker.
pub(super) struct Back {
    generation: u64,
    engine: Box<Engine>,
    stepped: Option<Stepped>,
    tried: Option<Result<Candidate, String>>,
}

impl Policies {
    /// An error says why the session cannot have the policies its configuration asks for.
    pub(super) fn new(
        config: &mut Config,
        models: &HashMap<String, Arc<dyn Model>>,
    ) -> Result<Self, String> {
        let Some(policy) = config.policy.as_mut() else {
            return Ok(Self::default());
        };
        for (field, model) in [
            ("model", &policy.model),
            ("after_round", &policy.after_round),
        ] {
            if let Some(model) = model.as_ref().filter(|it| !models.contains_key(*it)) {
                return Err(format!(
                    "policy.{field} is `{model}`, which is not among the session's models"
                ));
            }
        }
        if policy.ask_s <= 0.0 || Duration::try_from_secs_f64(policy.ask_s).is_err() {
            return Err("policy.ask_s must be above 0".into());
        }
        policy.helper = Some(helper(policy)?);
        let writing = match &policy.instructions {
            None => WRITING.into(),
            Some(path) => std::fs::read_to_string(path)
                .map_err(|error| format!("policy.instructions: {}: {error}", path.display()))?
                .replace(POLICIES_BEFORE, POLICIES),
        };
        Ok(Self {
            writing,
            ..Self::default()
        })
    }
}

impl Slot {
    /// Whether there is a policy in it that is not over.
    fn runs(&self) -> bool {
        self.installed && self.over.is_none()
    }
}

impl Session {
    // ---- whoever has one ----

    /// Whether a policy acts for the task under way.
    pub(super) fn policy_acts(&self) -> bool {
        let slot = self.policy.slot.as_ref();
        slot.is_some_and(|slot| slot.runs() && slot.task.is_some())
    }

    /// Whether agent `i`'s policy has yet to take its first step, for which the right to act was asked:
    /// there is nothing of it to look at before.
    pub(super) fn policy_begins(&self, i: usize) -> bool {
        let slot = self.policy.slot.as_ref().filter(|slot| slot.agent == i);
        slot.is_some_and(|slot| slot.runs() && !slot.held && slot.last_step.is_none())
            && self.policy_acts()
            && !self.has_right(i)
    }

    /// The agent that has a policy outside any task, or is trying one: Live.
    pub(super) fn own_policy(&self) -> Option<usize> {
        let slot = self.policy.slot.as_ref();
        let slot = slot.filter(|slot| slot.task.is_none() && slot.over.is_none());
        let trial = self.policy.trial.as_ref().map(|trial| trial.agent);
        slot.map(|slot| slot.agent)
            .or(trial.filter(|agent| self.is_live(*agent)))
    }

    /// The number of the policy there is, as whoever changes it calls it.
    pub(super) fn policy_version(&self) -> u64 {
        self.policy.slot.as_ref().map_or(0, |slot| slot.revision)
    }

    /// Whether the policy that runs is agent `i`'s.
    fn has_policy(&self, i: usize) -> bool {
        let slot = self.policy.slot.as_ref();
        slot.is_some_and(|slot| slot.runs() && slot.agent == i)
    }

    /// Why agent `i` can have none, in words for whoever asks for one.
    fn no_policy(&self, i: usize) -> Option<&'static str> {
        if self.config.policy.is_none() {
            return Some(
                "policies are off in this session (`session.policy.on` in its configuration): go \
                 on step by step",
            );
        }
        if self.path(i).checked() {
            return Some("this team requires individual action checks and cannot have a policy");
        }
        let acts = !self.live() || self.acts_now(i);
        if self.config.read_only() || !self.agents[i].config.may_act || !acts {
            return Some("only the one that has the right to act may have a policy");
        }
        None
    }

    /// Agent `i` says what becomes of its policy. `None`: that is known once the change was
    /// tried ([`Session::policy_went`]).
    pub(super) fn policy_given(&mut self, i: usize, policy: Policy) -> Option<Result<(), String>> {
        const NONE: &str = "no policy of yours runs: give a whole one";
        if let Some(why) = self.no_policy(i) {
            return Some(Err(why.into()));
        }
        let mut from = None;
        let policy = match policy {
            Policy::Take(number) => match self.earlier(i, number) {
                Some((name, kept)) => {
                    from = Some(name.clone());
                    Policy::Whole(kept.source.clone())
                }
                None => return Some(Err(format!("there is no policy {number} of before"))),
            },
            policy => policy,
        };
        let runs = self.has_policy(i);
        let change = match policy {
            Policy::Whole(source) => Change::Whole(source),
            _ if !runs => return Some(Err(NONE.into())),
            Policy::Patch(functions) => Change::Patch(functions),
            Policy::Back(revision) => Change::Back(revision),
            Policy::Take(_) => unreachable!("it is a whole one by now"),
            Policy::GoOn => {
                self.policy_resumes();
                return Some(Ok(()));
            }
            Policy::Stop(why) => {
                self.policy_ends(&why.into());
                return Some(Ok(()));
            }
        };
        if !runs {
            self.policy_ends(&say!("why.other_policy"));
        }
        let why = match &change {
            Change::Patch(patch) => policies::why_of(patch).unwrap_or_default(),
            _ => String::new(),
        };
        self.policy.trial = Some(Trial {
            agent: i,
            change: Some(change),
            from,
            why,
        });
        None
    }

    /// The change agent `i` gave is in, or `Err` says why not.
    fn policy_went(&mut self, i: usize, result: Result<(), String>) {
        if self.is_live(i) {
            return self.live_policy_answer(result);
        }
        if let Some(mut run) = self.agents[i].mind.run.take() {
            if let Some(name) = run.policy_waited_for() {
                self.policy_stepped(i, &mut run, name, result);
            }
            self.agents[i].mind.run = Some(run);
        }
    }

    /// A step about a policy in the round `run` of agent `i`.
    pub(super) fn policy_step(&mut self, i: usize, run: &mut Run, policy: Policy) {
        let name = match &policy {
            Policy::Whole(_) => "policy".into(),
            Policy::Patch(_) => "patch".into(),
            Policy::Back(revision) => format!("back {revision}"),
            Policy::Take(number) => format!("take {number}"),
            Policy::GoOn => "go on".into(),
            Policy::Stop(why) => format!("stop policy {why}"),
        };
        let goes_on = policy == Policy::GoOn;
        match self.policy_given(i, policy) {
            // Said with every look, it would leave no room for what was done.
            Some(Ok(())) if goes_on => (run.noted, run.progress) = (true, true),
            Some(result) => self.policy_stepped(i, run, name, result),
            None => run.waits_for_policy(name),
        }
    }

    /// What came of it is known.
    fn policy_stepped(
        &mut self,
        i: usize,
        run: &mut Run,
        name: String,
        result: Result<(), String>,
    ) {
        run.text += &format!("{name}\n");
        // It is what the round is for, though nothing of it shows on the screen by itself.
        run.noted = true;
        run.progress |= result.is_ok();
        let slot = self.policy.slot.as_mut();
        if let Some(slot) = slot.filter(|slot| slot.agent == i) {
            slot.refused |= result.is_err();
        }
        let what = result.map_or_else(What::Bad, |()| What::Fine);
        run.cmds.push(Cmd {
            line: name.clone(),
            what,
        });
        self.has_stepped(i, &run.cmds[run.cmds.len() - 1..], &Line::from(&*name));
    }

    /// Agent `i` acts itself, which ends its policy. `Ok(false)` while what that had on its way is
    /// still being taken back; `Err` for what does not act and would only hold the policy up.
    pub(super) fn policy_gives_way(
        &mut self,
        i: usize,
        action: &Action,
    ) -> Result<bool, &'static str> {
        if self.has_policy(i) {
            if let Action::Wait { .. } = action {
                return Err(
                    "your policy acts meanwhile, and a `wait` would hold it up: wait in \
                            your own code",
                );
            }
            self.policy_ends(&say!("why.acts_itself"));
            self.policy_advance();
        }
        let slot = self.policy.slot.as_ref();
        Ok(!slot.is_some_and(|slot| slot.agent == i && matches!(slot.engine, At::Away)))
    }

    // ---- held, let go on, over ----

    /// The policies, when work is broken off.
    pub(super) fn policy_break(&mut self, by: Break<'_>) {
        match by {
            Break::Words => self.policy_held(&say!("why.user_said")),
            Break::Begins => {
                self.policies_over(&say!("why.new_task"));
                // Nothing that was asked or said in the task before holds.
                self.policy.asks = questions::Asks::default();
            }
            Break::Pause => self.policy_held(&say!("why.paused")),
            // What is of a task ends or is held with that.
            Break::Stop { .. } => self.own_policy_ends(&say!("why.stopped_acting")),
            Break::Ends => self.policies_over(&say!("why.task_over")),
            Break::Heard { .. } | Break::Halt | Break::Ended | Break::Told => {}
            // Live's own ends as Live goes off.
            Break::Left => {}
        }
    }

    /// Nothing more of the policy is done until its owner has looked and said how it goes on: the
    /// task was paused, the user said something new. One that is only asked for, or being tried, does
    /// not come. By itself where the screen it was for is another, or is not seen, and the task goes
    /// on.
    pub(super) fn policy_held(&mut self, why: &Wording) {
        self.policy_dropped(why);
        let Some(slot) = self.policy.slot.as_mut().filter(|slot| slot.runs()) else {
            return;
        };
        if slot.task.is_none() {
            return self.policy_ends(why);
        }
        if !std::mem::replace(&mut slot.held, true) {
            slot.news = true;
            self.policy_event(PolicyEvent::Held, why);
        }
    }

    fn policy_resumes(&mut self) {
        let work = self.work;
        let slot = self.policy.slot.as_mut().expect("the caller saw it run");
        slot.work = work;
        if std::mem::replace(&mut slot.held, false) {
            self.policy_event(PolicyEvent::Resumed, &Wording::default());
        }
    }

    /// What was asked for and has not begun does not come, for the reason `why`.
    fn policy_dropped(&mut self, why: &Wording) {
        self.policy_unasked();
        if let Some((_, asked)) = self.policy.asked.take() {
            self.policy.left = Some((asked, why.to_string()));
        }
        if let Some(trial) = self.policy.trial.take() {
            self.policy_went(trial.agent, Err(format!("it was not tried: {why}")));
        }
    }

    /// Live's own policy is over: Live acts itself or goes off, took it back, or was refused the
    /// right to act; or the session stopped acting.
    pub(super) fn own_policy_ends(&mut self, why: &Wording) {
        if self.own_policy().is_some() {
            self.policy_dropped(why);
            self.policy_ends(why);
        }
    }

    /// Nobody's policy goes on: the right to act goes elsewhere, or the task is over. An agent whose
    /// place the writer has gets it back.
    pub(super) fn policies_over(&mut self, why: &Wording) {
        self.policy_dropped(why);
        self.policy_ends(why);
        self.writer_off(why);
        if !self.live() {
            // Nobody goes on.
            self.policy.left = None;
        }
    }

    /// The policy is over, for the reason `why`: what it has on its way is taken back, and what it
    /// holds down let go of, as soon as its engine is there ([`Session::policy_advance`]).
    fn policy_ends(&mut self, why: &Wording) {
        let Some(slot) = (self.policy.slot.as_mut()).filter(|slot| slot.over.is_none()) else {
            return;
        };
        let ran = slot.since.map_or(Duration::ZERO, |since| since.elapsed());
        slot.over = Some((why.to_string(), ran));
        slot.news = true;
        if !slot.installed {
            return;
        }
        let (task, perceives) = (slot.task, slot.perceives);
        self.policy_event(PolicyEvent::Ended, why);
        if perceives {
            self.perceive_normal();
        }
        if task.is_none() {
            return self.live_policy_told(format!("the policy is over: {why}"), true);
        }
        // What it did was the task's work: the time of its questions counts from here. Nobody is
        // asked over a picture that is gone.
        let unseen = self.capture_down.is_some();
        if let Some(task) = self.task.as_mut() {
            let now = Instant::now();
            task.idle_since = now;
            if unseen {
                task.look_after = Some(now);
            }
        }
    }

    /// Its engine is there after its end: what is to be known of it is kept, and the engine goes.
    fn policy_closes(&mut self) {
        let Some(slot) = (self.policy.slot.as_mut()).filter(|slot| slot.over.is_some()) else {
            return;
        };
        let At::Home(engine) = &slot.engine else {
            return;
        };
        let mut ledger = engine.ledger();
        for input in slot.queued.drain(..) {
            if let Input::Receipt(receipt) = input {
                ledger.heard(&receipt);
            }
        }
        let closed = At::Closed(Box::new((engine.stands(slot.seen_us), ledger)));
        if let At::Home(engine) = std::mem::replace(&mut slot.engine, closed) {
            self.policy_kept(&engine);
        }
    }

    fn perceive_normal(&mut self) {
        let max_fps = self.config.capture.max_fps;
        self.send(CoreMessage::Perceive(Perceive {
            mode: PerceiveMode::Normal,
            max_fps,
            elements: ElementsWhen::OnChange,
        }));
    }

    // ---- the engine ----

    /// The shell's clock now, from the last message it sent.
    pub(super) fn shell_now(&self) -> Micros {
        match self.shell_clock {
            Some((sent_us, at)) => sent_us + (Instant::now() - at).as_micros() as Micros,
            None => 0,
        }
    }

    /// A message of the shell's the engine needs: frames, the results of the policy's actions,
    /// and the text the shell read for it.
    pub(super) fn policy_input(&mut self, message: &ShellMessage, block: &Bytes, sent_us: Micros) {
        let Some(slot) = self.policy.slot.as_mut() else {
            return;
        };
        if let At::Closed(closed) = &mut slot.engine {
            // What became of an action it had sent, for the task's next one.
            if let ShellMessage::Receipt(receipt) = message {
                closed.1.heard(receipt);
            }
            return;
        }
        let input = match message {
            ShellMessage::Frame(frame) => {
                let jpeg = match (&self.world.frame, block.is_empty()) {
                    (Some(previous), true) => previous.jpeg.clone(),
                    _ => block.clone(),
                };
                slot.frames.push_back(Basis {
                    id: frame.frame_id,
                    captured_us: frame.captured_us,
                    sent_us,
                    received: Instant::now(),
                    geometry: frame.geometry,
                });
                if slot.frames.len() > FRAMES_KEPT {
                    slot.frames.pop_front();
                }
                Input::Frame {
                    frame: Box::new(frame.clone()),
                    jpeg,
                }
            }
            ShellMessage::Receipt(receipt) if receipt.action_id.starts_with('p') => {
                Input::Receipt(receipt.clone())
            }
            ShellMessage::Settled(settled) if settled.action_id.starts_with('p') => {
                Input::Settled(settled.clone())
            }
            ShellMessage::OcrResult(result) if !for_a_target(result.request_id) => {
                Input::Ocr(result.clone())
            }
            ShellMessage::OcrFailed(failed) if !for_a_target(failed.request_id) => {
                Input::OcrFailed(failed.clone())
            }
            _ => return,
        };
        let ran = match &input {
            Input::Receipt(receipt) if receipt.status == ReceiptStatus::Applied => {
                let track = self.world.actions.get(&receipt.action_id);
                track.map(|track| track.line.clone())
            }
            _ => None,
        };
        slot.queued.push(input);
        // The stuck rules and the agents that watch count it as the acting agent's.
        if let Some(line) = ran.filter(|_| slot.task.is_some()) {
            self.policy_ran(&line);
        }
    }

    /// Whether nothing of the policy is to happen now, whatever it decides.
    fn policy_is_still(&self) -> bool {
        let Some(slot) = self.policy.slot.as_ref() else {
            return true;
        };
        let runs = |id: u64| {
            let task = self.task.as_ref();
            task.is_some_and(|task| task.id == id && task.state == TaskState::Running)
        };
        !slot.runs()
            || slot.held
            || !self.has_right(slot.agent)
            || self.capture_down.is_some()
            || self.screen_hidden()
            || !slot.task.is_none_or(runs)
    }

    /// Does what has become possible: a step of the engine, a change to be tried.
    pub(super) fn policy_advance(&mut self) {
        if self.policy.slot.is_none() && self.policy.trial.is_none() {
            return;
        }
        let still = self.policy_is_still();
        let now_us = self.shell_now();
        let slot = self.policy.slot.as_mut();
        let engine = slot.and_then(|slot| match &mut slot.engine {
            At::Home(engine) => Some(engine),
            At::Away | At::Closed(_) => None,
        });
        let lets_go = match engine {
            Some(engine) if still => engine.hold(now_us),
            Some(engine) => {
                engine.release(now_us);
                Vec::new()
            }
            None => Vec::new(),
        };
        self.policy_does(lets_go);
        self.policy_closes();
        self.policy_makes_room();
        self.policy_steps();
    }

    /// A change that begins a policy needs an engine of its own: one works in the app that was in
    /// front when its policy was given.
    fn policy_makes_room(&mut self) {
        let Some(Trial {
            agent,
            change: Some(_),
            ..
        }) = self.policy.trial
        else {
            return;
        };
        let task = self.task.as_ref().filter(|_| self.live()).map(|it| it.id);
        let mut carried = None;
        if let Some(slot) = self.policy.slot.as_ref() {
            if slot.agent == agent && slot.task == task && slot.over.is_none() {
                return;
            }
            // What was bought under the task's last policy is bought under this one too.
            match &slot.engine {
                At::Closed(closed) if slot.task == task => {
                    carried = Some((closed.1.clone(), slot.tried));
                }
                _ if slot.task == task => return,
                _ => {}
            }
        }
        let policy = self.config.policy.as_ref().expect("the caller saw it");
        self.policy.engines += 1;
        let (generation, started_us) = (self.policy.engines, self.shell_now());
        // Live's own is changed by its words, and nobody looks back.
        let most = policy.recorded_mb.saturating_mul(1 << 20);
        let reel = task.filter(|_| most > 0).and_then(|_| Reel::new(most).ok());
        let mut engine = Engine::isolated(
            policy.engine.clone(),
            started_us,
            generation,
            policy.helper.clone().expect("named when the session began"),
        );
        engine.equip(tools::list(policy.told_from()));
        let tried = carried.as_ref().map_or(0, |(_, tried)| *tried);
        if let Some((ledger, _)) = carried {
            engine.carry(ledger);
        }
        let mut record = engine.record();
        record["task"] = json!(task);
        self.record_engine(generation, record);
        let writer = self.policy.writer.as_ref();
        if let Some(app) = writer.and_then(|writer| writer.app) {
            engine.works_in(app);
        }
        let wanted = match (writer, &self.task) {
            (Some(writer), _) => writer.asked.clone(),
            (None, Some(it)) if task.is_some() => it.text.clone(),
            _ => self.working.words().into(),
        };
        let writer = writer.map(|it| it.model.as_str());
        let config = &self.agents[agent].config;
        let by = writer.or(config.model_name()).or(config.title.as_deref());
        let mut slot = Slot {
            agent,
            wanted,
            by: by.unwrap_or(&config.name).into(),
            task,
            engine: At::Home(Box::new(engine)),
            generation,
            started_us,
            reel,
            sources: BTreeMap::new(),
            queued: Vec::new(),
            frames: VecDeque::new(),
            last_step: None,
            from: None,
            revision: 0,
            version: 0,
            tried,
            ended: 0,
            played: Vec::new(),
            shown: None,
            installed: false,
            held: false,
            over: None,
            told: false,
            work: self.work,
            since: None,
            acts: 0,
            seen_us: self.shell_now(),
            news: false,
            refused: false,
            looked_for: false,
            perceives: false,
        };
        // The engine starts from the frame there is.
        if let Some(frame) = &self.world.frame {
            slot.queued.push(Input::Frame {
                frame: Box::new(frame.meta.clone()),
                jpeg: frame.jpeg.clone(),
            });
            slot.frames.push_back(Basis {
                id: frame.meta.frame_id,
                captured_us: frame.meta.captured_us,
                sent_us: frame.sent_us,
                received: frame.received,
                geometry: frame.meta.geometry,
            });
        }
        self.policy.slot = Some(slot);
    }

    /// Sends the engine to the worker when there is something for it.
    fn policy_steps(&mut self) {
        let ticks = !self.policy_is_still();
        let now_us = self.shell_now();
        let slot = self.policy.slot.as_mut();
        let Some(slot) = slot.filter(|slot| matches!(slot.engine, At::Home(_))) else {
            return;
        };
        if std::mem::take(&mut slot.looked_for) {
            return;
        }
        let due = |at: Instant| at.elapsed() >= STEP_EVERY;
        let ticks_now = ticks && slot.last_step.is_none_or(due);
        let trial = self.policy.trial.as_mut();
        let trial = trial.filter(|it| it.agent == slot.agent && slot.over.is_none());
        let change = trial.and_then(|trial| trial.change.take());
        let steps = ticks_now || !slot.queued.is_empty();
        if change.is_none() && !steps {
            return;
        }
        let At::Home(mut engine) = std::mem::replace(&mut slot.engine, At::Away) else {
            unreachable!("seen just now");
        };
        let inputs = std::mem::take(&mut slot.queued);
        slot.last_step = Some(Instant::now());
        let change = change.map(|change| {
            slot.tried += 1;
            (change, slot.tried)
        });
        let (generation, inner) = (slot.generation, self.inner.clone());
        let reel = slot.reel.clone().filter(|_| slot.installed);
        tokio::task::spawn_blocking(move || {
            let jpeg = |input: &Input| match input {
                Input::Frame { jpeg, .. } => Some(jpeg.clone()),
                _ => None,
            };
            let pictures: Vec<Bytes> = inputs.iter().filter_map(jpeg).collect();
            let stepped = steps.then(|| engine.step(inputs, now_us));
            if let (Some(reel), Some(stepped)) = (reel, &stepped) {
                reel.add(stepped, &pictures);
            }
            let tried = change.map(|(change, revision)| engine.prepare(change, revision));
            let _ = inner.send(Inner::Policy(Box::new(Back {
                generation,
                engine,
                stepped,
                tried,
            })));
        });
        if ticks {
            self.after(STEP_EVERY, Timer::Tick);
        }
    }

    /// The engine came back from the worker.
    pub(super) fn policy_back(&mut self, back: Back) {
        let Back {
            generation,
            mut engine,
            stepped,
            tried,
        } = back;
        let still = self.policy_is_still();
        let slot = self.policy.slot.as_mut();
        let Some(slot) = slot.filter(|slot| slot.generation == generation) else {
            // Another task's, over since.
            return;
        };
        let mut does = Vec::new();
        for output in stepped.iter().flat_map(|stepped| &stepped.outputs) {
            match output {
                // What it decided while it was being held or ended is not done. Letting go is.
                Output::Act(act) if still && act.action != (Action::ReleaseAll {}) => {
                    engine.not_sent(&act.action_id);
                }
                output => does.push(output.clone()),
            }
        }
        slot.engine = At::Home(engine);
        if let Some(stepped) = stepped {
            self.record_engine(generation, stepped.record);
        }
        self.policy_does(does);
        if let Some(tried) = tried {
            self.policy_tried(tried);
        }
        self.record_rounds();
        self.policy_counts();
        self.policy_shows();
    }

    /// What came of the rounds that are over since they were counted last.
    fn record_rounds(&self) {
        let slot = self.policy.slot.as_ref().expect("the caller has one");
        let At::Home(engine) = &slot.engine else {
            return;
        };
        for round in engine.rounds().filter(|round| round.number > slot.ended) {
            self.record(json!({
                "kind": "policy", "event": "round", "task": self.policy_counts_for(slot),
                "generation": slot.generation, "number": round.number, "revision": round.by,
                "score": round.score, "ran_ms": round.ran_us / 1000, "why": round.why,
            }));
        }
    }

    /// Another round is over: when the revision that acts has played those it is judged by, and does
    /// better than all before it, that is said.
    fn policy_counts(&mut self) {
        let slot = self.policy.slot.as_mut().expect("the caller has one");
        let At::Home(engine) = &slot.engine else {
            return;
        };
        let last = engine.rounds().last().map(|round| round.over_us);
        let is_over = last != slot.played.last().map(|round| round.over_us);
        if is_over {
            slot.ended = engine.ended();
            let played = engine.rounds().map(|round| Played {
                score: round.score,
                ran_us: round.ran_us,
                over_us: round.over_us,
            });
            slot.played = played.collect();
        }
        // One gone back to has been judged.
        let is_new = engine.first_of(slot.revision) == slot.revision;
        if !is_over || !is_new || !slot.runs() {
            return;
        }
        let mut worth = engine.worth();
        let mine = worth.remove(&slot.revision);
        let Some(mine) = mine.filter(|mine| mine.rounds == policies::TRIAL) else {
            return;
        };
        let others = worth.iter().max_by(|a, b| a.1.score.total_cmp(&b.1.score));
        let Some((&best, before)) = others else {
            return;
        };
        // The user reads what they scored, so by that it has to be better too.
        let scores = policies::scores(engine.scored());
        let [theirs, own] = [best, slot.revision].map(|one| policies::mean(&scores[&one]));
        if mine.score > before.score && own > theirs {
            let beside = Some((engine.version(best), Some([theirs, own])));
            self.policy_event_beside(PolicyEvent::Better, &Wording::default(), beside);
        }
    }

    /// How the policy of a task stands, for the user who looks on.
    fn policy_shows(&mut self) {
        let slot = self.policy.slot.as_mut().expect("the caller has one");
        let (Some(task), At::Home(engine), true) = (slot.task, &slot.engine, slot.runs()) else {
            return;
        };
        let last = slot.shown.as_ref();
        if last.is_some_and(|(_, at)| at.elapsed() < SHOWN_EVERY) {
            return;
        }
        let mut shows = engine.shows();
        // Its own words are the line: what is counted beside them would only send it again.
        if shows.show.is_some() {
            shows = Shows {
                show: shows.show,
                version: shows.version,
                ..Shows::default()
            };
        }
        if last.is_none_or(|(last, _)| *last != shows) {
            slot.shown = Some((shows.clone(), Instant::now()));
            self.step(task, Step::PolicyShows(shows));
        }
    }

    /// The change that was tried goes in, unless what it was for is over.
    fn policy_tried(&mut self, tried: Result<Candidate, String>) {
        let trial = self.policy.trial.take_if(|trial| trial.change.is_none());
        let Some(Trial {
            agent, from, why, ..
        }) = trial
        else {
            return;
        };
        let candidate = match tried {
            Ok(candidate) => candidate,
            Err(why) => return self.policy_went(agent, Err(why)),
        };
        let (now_us, work) = (self.shell_now(), self.work);
        let slot = self.policy.slot.as_mut().expect("the caller saw it");
        let At::Home(engine) = &mut slot.engine else {
            unreachable!("the caller has just put it there");
        };
        let (perceive, revision) = (candidate.perceive(), candidate.revision());
        let before = engine.first_of(slot.revision);
        let source = candidate.source().to_string();
        let record = engine.install(candidate, now_us);
        engine.made_for(revision, &why);
        slot.sources.insert(revision, source);
        let first = !std::mem::replace(&mut slot.installed, true);
        slot.revision = revision;
        slot.version = engine.version(revision);
        let now = engine.first_of(revision);
        // One of before again: what is known of both by then is why.
        let back = (now != revision && now != before).then(|| {
            let each = policies::scores(engine.scored());
            let did = |revision| Some(policies::mean(each.get(&revision)?));
            (
                engine.version(before),
                did(before).zip(did(now)).map(<[f64; 2]>::from),
            )
        });
        let begun = from.clone();
        slot.from = from.or(slot.from.take());
        slot.held = false;
        slot.work = work;
        slot.since.get_or_insert_with(Instant::now);
        // It looks at once.
        slot.last_step = None;
        let perceived = std::mem::replace(&mut slot.perceives, perceive.is_some());
        let generation = slot.generation;
        self.record_engine(generation, record);
        match perceive {
            Some(perceive) => self.send(CoreMessage::Perceive(perceive)),
            None if perceived => self.perceive_normal(),
            None => {}
        }
        if self.own_policy().is_some() {
            self.operates(operations::By::Live, "its policy");
        }
        let event = match (first, &back) {
            (true, _) => PolicyEvent::Began,
            (_, Some(_)) => PolicyEvent::Back,
            (_, None) => PolicyEvent::Changed,
        };
        self.policy_event_beside(event, &why.into(), back);
        if let Some(name) = begun {
            self.policy_used(&name);
        }
        self.policy_went(agent, Ok(()));
    }

    /// What the engine decided.
    fn policy_does(&mut self, outputs: Vec<Output>) {
        for output in outputs {
            match output {
                Output::Act(act) => self.policy_act(act),
                Output::Ocr(ocr) => self.send(CoreMessage::Ocr(ocr)),
                Output::Cancel(ids) => self.send(CoreMessage::Cancel(Cancel {
                    target: CancelTarget::Actions { action_ids: ids },
                })),
                Output::Said(text) => {
                    self.policy_event(PolicyEvent::Said, &text.as_str().into());
                    self.policy_news(|| format!("the policy says: {text}"));
                }
                Output::Failing(Some(why)) => {
                    let slot = self.policy.slot.as_ref().expect("it came of one");
                    self.record(json!({
                        "kind": "policy", "event": "fails", "task": self.policy_counts_for(slot),
                        "generation": slot.generation, "revision": slot.revision, "why": why,
                    }));
                    self.policy_news(|| format!("the policy fails: {why}"));
                }
                Output::Failing(None) => {}
                Output::Done(text) => {
                    self.policy_ends(&say!("why.says_done", text = text));
                    // There is nothing left to look on at.
                    self.writer_off("it is done");
                }
            }
        }
    }

    /// Its owner may not want to wait for the next look with this.
    fn policy_news(&mut self, words: impl FnOnce() -> String) {
        let slot = self.policy.slot.as_mut().expect("something of it came");
        slot.news = true;
        if slot.task.is_none() {
            self.live_policy_told(words(), false);
        }
    }

    /// What became of the policy, for the user and the records. What its engine did has records of
    /// its own, of the kind `policy`.
    fn policy_event(&mut self, event: PolicyEvent, detail: &Wording) {
        self.policy_event_beside(event, detail, None);
    }

    /// With the version it is compared with, and what that one and this one did on average.
    fn policy_event_beside(
        &mut self,
        event: PolicyEvent,
        detail: &Wording,
        beside: Option<(u64, Option<[f64; 2]>)>,
    ) {
        let slot = self.policy.slot.as_ref().expect("it is about one");
        let score = match &slot.engine {
            At::Home(engine) => engine.stands(Micros::MAX).score,
            At::Away | At::Closed(_) => None,
        };
        let task = self.policy_counts_for(slot);
        let (was, means) = beside.map_or((None, None), |(was, means)| (Some(was), means));
        let mut record = json!({
            "kind": "policy_event", "event": event, "task": task, "generation": slot.generation,
            "revision": slot.revision, "version": slot.version,
        });
        if let Some(was) = was {
            record["was"] = json!(was);
            record["means"] = json!(means);
        }
        if !detail.is_empty() {
            record["detail"] = json!(detail);
        }
        if let Some(score) = score {
            record["score"] = json!(score);
        }
        self.record(record);
        let step = Step::Policy {
            event,
            revision: slot.revision,
            version: slot.version,
            was,
            means,
            detail: detail.clone(),
            score,
        };
        self.step(task, step);
    }

    /// The number of the task, or of what is done at once, that its actions are of.
    fn policy_counts_for(&self, slot: &Slot) -> u64 {
        let now = self.operation.as_ref().map(|now| now.id);
        slot.task.or(now).unwrap_or_default()
    }

    /// What the engine of this number did. Its single steps are left out of the records: who wants to
    /// replay them has them elsewhere ([`crate::Records::with_policy_steps`]).
    fn record_engine(&self, generation: u64, mut record: Value) {
        record["kind"] = json!("policy");
        record["generation"] = json!(generation);
        record["core_ms"] = json!(self.ms(Instant::now()));
        self.records.step(&record);
        if record["event"] != "step" {
            self.record(record);
        }
    }

    // ---- its actions ----

    /// Sends an action the policy decided on, as the agent it is of.
    fn policy_act(&mut self, act: PolicyAct) {
        let slot = self.policy.slot.as_ref().expect("it decided on it");
        // Letting go needs no leave but the right to act: it may come after its work is over.
        let by = match (&act.action, slot.task) {
            (Action::ReleaseAll {}, _) => By::LetGo,
            (_, Some(_)) => By::Policy,
            (_, None) => By::OwnPolicy,
        };
        // Its actions are the task's: with as many taken as that may take, this one is not sent and
        // the task ends.
        if by == By::Policy && self.at_most_actions() {
            return self.stop_at_most_actions();
        }
        let task = self.policy_counts_for(slot);
        if by == By::OwnPolicy && self.operation_is_at_most(task) {
            return self.policy_ends(&say!("why.at_most_at_once"));
        }
        let slot = self.policy.slot.as_ref().expect("seen above");
        let now = Instant::now();
        // A step that ran long may outlast the frames kept: the times then stay unknown in the
        // records, and the newest frame's geometry stands for the basis frame's.
        let kept = (slot.frames.iter()).find(|basis| basis.id == act.basis_frame);
        let basis = kept.copied().unwrap_or_else(|| Basis {
            id: act.basis_frame,
            captured_us: 0,
            sent_us: 0,
            received: now,
            geometry: (self.world.frame.as_ref())
                .expect("a policy acts only on a frame the session has seen")
                .meta
                .geometry,
        });
        let action_id = act.action_id.clone();
        let alone = Alone {
            by,
            task,
            agent: slot.agent,
            work: match by {
                By::LetGo => self.work,
                _ => slot.work,
            },
            id: Some(act.action_id),
            reply_id: format!("policy-{}", act.guard.revision),
            line: act.line,
            action: act.action,
            confirm: act.confirm,
            guard: Some(act.guard),
            stamps: Stamps {
                frame_id: act.basis_frame,
                frame_captured_us: basis.captured_us,
                frame_sent_us: basis.sent_us,
                frame_received: basis.received,
                request_sent: None,
                first_byte: None,
                first_text: None,
                line: now,
                act_sent: now,
            },
            geometry: basis.geometry,
            step: act.consequential.then_some(act.name),
        };
        let sent = self.goes_alone(alone, Self::policy_located);
        let slot = self.policy.slot.as_mut().expect("seen above");
        let (reason, why) = match sent {
            // Its receipt says so too; an agent may be asked before that comes.
            Ok(_) if by == By::LetGo => return self.world.held.clear(),
            Ok(_) => return slot.acts += 1,
            Err(Unsent::NoTarget(why)) => (Reason::StaleTarget, why),
            Err(Unsent::NoRight(why)) => (Reason::NotHolder, why.to_string()),
        };
        // The engine hears so, as from the gate.
        let received_us = self.shell_now();
        let slot = self.policy.slot.as_mut().expect("seen above");
        slot.queued.push(Input::Receipt(Receipt {
            action_id,
            status: ReceiptStatus::Rejected,
            reason: Some(reason),
            detail: Some(why),
            times: Times {
                received_us,
                checked_us: None,
                inject_start_us: None,
                inject_end_us: None,
            },
            held: Vec::new(),
            progress: None,
            way: None,
        }));
    }

    /// How the point of a policy's action was found, by the flow every caller's action goes
    /// through, on the newest frame's table alone: a policy acts at the pace of the frames, and
    /// the shell is not asked. A control it named was found in the table by its exact role and
    /// name, and its guard has the gate check that control again before the action is posted, and
    /// the app in front. `Ok(None)` for an action without a point; `Err` with why it is not sent
    /// when what it is for is not there.
    fn policy_located(&mut self, act: &Alone) -> Result<Option<Found>, Unsent> {
        let Some(want) = Want::of("", &act.action, &self.config.control_words) else {
            return Ok(None);
        };
        let at = want.at;
        let evidence = act.guard.iter().flat_map(|guard| &guard.evidence);
        let want = evidence
            .into_iter()
            .find_map(|evidence| match evidence {
                ra_protocol::Evidence::Control {
                    role,
                    name,
                    rect: Some(rect),
                    ..
                } if rect.x <= at[0]
                    && at[0] < rect.x + rect.w
                    && rect.y <= at[1]
                    && at[1] < rect.y + rect.h =>
                {
                    Some(Want::control(*role, name, at))
                }
                _ => None,
            })
            .unwrap_or(want);
        let said = want.said.clone();
        let frame = self.world.frame.as_ref();
        let frame = frame.expect("a policy acts only on a frame the session has seen");
        let screen = Screen::of(&frame.meta);
        let basis = LocateBasis {
            frame: frame.meta.frame_id,
            geometry: frame.meta.geometry,
            screen: &screen,
        };
        match self.locate(act.agent, &act.line, want, basis, act.by.goes().asks_where) {
            Locate::Now(Ok(found)) => Ok(Some(found)),
            Locate::Now(Err(missed)) => Err(Unsent::NoTarget(self.missed(&missed, &said))),
            Locate::Later(_) => unreachable!("nothing is asked for a policy"),
        }
    }

    // ---- the facts ----

    /// What agent `i` is told of its policy as its round begins.
    pub(super) fn policy_told(&mut self, i: usize) -> Option<Running> {
        let (now, now_us) = (Instant::now(), self.shell_now());
        let writes = self.policy.writes(i);
        let task = self.task.as_ref()?;
        let slot = self.policy.slot.as_mut()?;
        if slot.agent != i || slot.task != Some(task.id) || !slot.installed || slot.told {
            return None;
        }
        let stands = match &slot.engine {
            At::Home(engine) => engine.stands(slot.seen_us),
            At::Closed(closed) => closed.0.clone(),
            At::Away => unreachable!("its round waited for it"),
        };
        let mut rounds = stands.rounds;
        for round in &mut rounds {
            if round.over_us < slot.seen_us {
                round.end.clear();
            }
        }
        slot.seen_us = now_us;
        (slot.news, slot.refused) = (false, false);
        // The agent whose place the writer has is told when it has that back.
        slot.told = slot.over.is_some() && !writes;
        // The shell's clock, from the time the task began.
        let ran = now - task.began;
        let at = |us: Micros| ran.saturating_sub(Duration::from_micros(now_us.saturating_sub(us)));
        let did = stands.did.into_iter().map(|one| Acted {
            line: one.line,
            status: one.status,
            reason: one.reason,
            times: one.times,
            at: at(one.at_us),
        });
        let said = stands.said.into_iter().map(|one| Said {
            text: one.text,
            times: one.times,
            at: at(one.at_us),
            saw: one.saw,
        });
        let (ended, ran) = match &slot.over {
            Some((why, ran)) => (Some(why.clone()), *ran),
            None => (None, slot.since.map_or(Duration::ZERO, |since| now - since)),
        };
        Some(Running {
            revision: stands.revision,
            started_us: slot.started_us,
            same_as: stands.same_as,
            source: stands.source,
            state: stands.state,
            held: slot.held,
            did: did.collect(),
            said: said.collect(),
            score: stands.score,
            tried: (stands.tried.into_iter())
                .map(|one| Tried {
                    revision: one.revision,
                    began: one.began,
                    best: one.best,
                    ran: Duration::from_micros(one.ran_us),
                })
                .collect(),
            rounds,
            worth: stands.worth,
            lag_ms: stands.lag_ms,
            ticks: stands.ticks,
            failing: stands.failing.map(|failing| Failing {
                why: failing.why,
                times: failing.times,
                since: at(failing.since_us),
            }),
            transactions: stands.transactions,
            facts: stands.facts,
            ran,
            ended,
        })
    }

    /// Whether agent `i`'s policy is to be looked at again ([`crate::cx::Cx::policy_due`]).
    pub(super) fn policy_is_due(&self, i: usize) -> bool {
        let slot = self.policy.slot.as_ref().filter(|_| self.has_policy(i));
        let Some(slot) = slot.filter(|slot| !slot.held && !slot.refused) else {
            return true;
        };
        match &slot.engine {
            At::Home(engine) => engine.is_due(slot.seen_us, policies::TRIAL),
            At::Away => false,
            At::Closed(_) => true,
        }
    }

    /// What is recorded of agent `i`'s policy, over or not ([`crate::cx::Cx::policy_recorded`]).
    pub(super) fn policy_recorded(&self, i: usize) -> Option<Recorded> {
        let policy = self.config.policy.as_ref()?;
        let slot = self.policy.slot.as_ref().filter(|slot| slot.agent == i)?;
        let over = Over {
            reel: slot.reel.clone()?,
            settings: policy.engine.clone(),
            helper: policy.helper.clone(),
            tools: tools::list(policy.told_from()),
            started_us: slot.started_us,
            current: slot.sources.get(&slot.revision)?.clone(),
            sources: slot.sources.clone(),
        };
        Some(Recorded {
            over,
            rounds: (slot.ended, slot.played.clone()),
        })
    }

    /// Whether whoever looks on at agent `i`'s policy need not wait any longer.
    pub(super) fn policy_has_news(&self, i: usize) -> bool {
        let slot = self.policy.slot.as_ref();
        !self.has_policy(i) || slot.is_some_and(|slot| slot.news)
    }

    /// How a policy is written, for agent `i`'s model, which is to; with how it answers, unless that
    /// is said to it elsewhere.
    pub(super) fn policy_writing(&mut self, i: usize, answers: bool) -> String {
        let tools = self.kept_tools();
        let tools = tools
            .iter()
            .map(|tool| format!("- {}", tool.about.trim()))
            .collect();
        let policies = policies::earlier(&self.kept_policies(i));
        let writing = self.policy.writing.as_str();
        let (what, how) = writing.split_once(ANSWER).unwrap_or((writing, ""));
        let how = if answers { how } else { "" };
        let lines = |lines: Vec<String>| match lines.is_empty() {
            true => "(none yet)".into(),
            false => lines.join("\n"),
        };
        let text = format!("{what}{how}").trim_end().to_string();
        text.replace(TOOLS, &lines(tools))
            .replace(POLICIES, &lines(policies))
    }

    /// The policies of earlier times, for agent `i`, which calls them by their numbers here.
    pub(super) fn kept_policies(&mut self, i: usize) -> Vec<KeptPolicy> {
        let policy = self.config.policy.as_ref();
        let folder = policy.and_then(PolicyConfig::told_from);
        let kept = folder.map_or(Vec::new(), kept::list);
        self.told_of(i, kept)
    }

    /// Agent `i` calls the kept policies by their numbers here from now on.
    fn told_of(&mut self, i: usize, kept: Vec<Kept>) -> Vec<KeptPolicy> {
        let named = (kept.into_iter()).map(|one| {
            let policy = KeptPolicy {
                wanted: one.wanted,
                score: one.score,
                ran: Duration::from_secs(one.ran_s),
                by: one.by,
                source: one.source,
            };
            (one.name, policy)
        });
        let named: Vec<_> = named.collect();
        let kept = named.iter().map(|(_, policy)| policy.clone()).collect();
        self.policy.earlier.insert(i, named);
        kept
    }

    fn earlier(&self, i: usize, number: u64) -> Option<&(String, KeptPolicy)> {
        let kept = self.policy.earlier.get(&i)?;
        kept.get(usize::try_from(number).ok()?.checked_sub(1)?)
    }

    fn kept_tools(&self) -> Vec<tools::Tool> {
        let policy = self.config.policy.as_ref();
        policy.map_or(Vec::new(), |policy| tools::list(policy.told_from()))
    }

    pub(super) fn tools_told(&self) -> Vec<Tool> {
        let tools = self.kept_tools().into_iter().map(|tool| Tool {
            name: tool.name,
            about: tool.about,
            by: tool.by,
        });
        tools.collect()
    }

    pub(super) fn tool_source(&self, i: usize, name: &str) -> Option<String> {
        if let Ok(number) = name.parse() {
            return (self.earlier(i, number)).map(|(_, kept)| kept.source.clone());
        }
        let policy = self.config.policy.as_ref()?;
        tools::source(policy.told_from(), name)
    }
}

/// The program that runs the JavaScript: the one the configuration names, or the one beside the
/// running program. An error when it is not there.
fn helper(config: &PolicyConfig) -> Result<PathBuf, String> {
    let helper = match &config.helper {
        Some(named) => named.clone(),
        None => std::env::current_exe()
            .map_err(|error| format!("policy: where this program is, is not known: {error}"))?
            .with_file_name(format!("ra-policy-engine{}", std::env::consts::EXE_SUFFIX)),
    };
    if !helper.is_file() {
        return Err(format!(
            "policy: the program that runs policies, `{}`, is not there",
            helper.display()
        ));
    }
    Ok(helper)
}
