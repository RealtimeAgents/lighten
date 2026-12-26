//! A session's settings, as a configuration file holds them.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use ra_cli_agent::{Acp, CliAgent};
use ra_model::{Observation, PointsConfig, Thresholds, used};
use ra_protocol::{CaptureTarget, Display, Settle};
use serde::{Deserialize, Deserializer, Serialize};

use crate::ability::AskConfig;
use crate::control_words::ControlWords;
use crate::instant::InstantCommand;
use crate::member::AnyMember;
use crate::member::Team;
use crate::retry::RetryConfig;

/// Written out it is the settings that the first record of a run has beside the team ([`crate::classes::files`]):
/// what that record says elsewhere is left out.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub capture: CaptureConfig,
    /// The least time between two actions' first events, in milliseconds.
    #[serde(default = "default_action_gap_ms")]
    pub action_gap_ms: u32,
    #[serde(default)]
    pub settle: SettleConfig,
    #[serde(default)]
    pub wait_still: WaitStillConfig,
    #[serde(default)]
    pub earlier_tasks: EarlierTasksConfig,
    /// What the user wants kept beyond a task ([`crate::memory`]).
    #[serde(default)]
    pub memory: MemoryConfig,
    /// The team in use ([`crate::classes`]). Resolved once, before looking up models.
    #[serde(default, skip_serializing)]
    pub team: Option<crate::classes::InUse>,
    /// Live, for every team whose file does not say otherwise. Left out: only those that do have it.
    #[serde(default, skip_serializing)]
    pub live: Option<crate::classes::blocks::LiveBlock>,
    /// What those files came to, for the records.
    #[serde(skip)]
    pub chosen: Vec<crate::classes::Chosen>,
    /// How the agents work together, as those files have it: the member that takes the tasks,
    /// with those it needs. Without it the first agent that may act takes them, or whatever does
    /// what the agents say of each other.
    #[serde(skip)]
    pub members: Option<Team>,
    /// The members of the teams that do a part of the work in that one.
    #[serde(skip)]
    pub inner: BTreeMap<String, AnyMember>,
    /// The code of the classes those files pick, where they have some.
    #[serde(skip)]
    pub code: Vec<crate::classes::Coded>,
    /// Where the session finds the talk of the one before it, and leaves its own: the same for all
    /// that one app starts.
    #[serde(skip)]
    pub talk: crate::Talk,
    /// What was spent so far, which `budget_usd` counts from. Left as it is: nothing.
    #[serde(skip)]
    pub spent: crate::Spent,
    /// The Python files that code is in, by name, each with the SHA-256 of what was in it: for the
    /// records, which have their texts beside them.
    #[serde(skip)]
    pub python: BTreeMap<String, String>,
    /// Which switches, Live and Persistent, that was made for. Agents that are written out take
    /// both. [`Config::why_not`] has it in words.
    #[serde(skip, default = "crate::classes::Takes::all")]
    pub takes: crate::classes::Takes,
    /// The agents whose model may be a Live one as well ([`Config::with_live`]).
    #[serde(skip)]
    pub open: Vec<String>,
    /// The agents that act by a hand their team brings: what `hand` has to find and check
    /// things, before an action and after it, is not for them.
    #[serde(skip)]
    pub own_hand: BTreeSet<String>,
    /// The helper models of every action, whatever the team.
    /// Resolved with it. Left out: none.
    #[serde(default, skip_serializing)]
    pub hand: Option<crate::classes::HandConfig>,
    /// What `hand` was, for the records.
    #[serde(skip)]
    pub held: Option<crate::classes::HandConfig>,
    /// The first one that may act holds the right to act when a task starts.
    #[serde(default, skip_serializing)]
    pub agents: Vec<AgentConfig>,
    /// What the agents ask each other: what the team and its `hand` come to. No
    /// configuration says it.
    #[serde(skip)]
    pub checks: Option<crate::checks::Checks>,
    /// A task is told its goal once and goes on by itself until that is reached: its model writes
    /// the goal as a list, `done` ends the task only with nothing left on it and once checked, by
    /// the model that checks a `done` or else by its own on a new picture, and the acting agent
    /// can yield the desktop and wait for the clock or a screen change. Left out: false.
    #[serde(default)]
    pub persistent: bool,
    /// When an agent is asked again after a request that got no answer or a reply nothing came of,
    /// and how many of them in a row end a task that is not persistent.
    #[serde(default)]
    pub retry: RetryConfig,
    /// How many seconds a persistent task waits for the user where it cannot go on without them:
    /// paused, because they took the mouse and the keyboard, or with a question open and nothing
    /// else to do. What they say to a paused one, and its answer, begin the time anew. Then it
    /// ends, and says what is done and what is left. Above 0. Left out: 300.
    #[serde(default = "default_persistent_pause_s")]
    pub persistent_pause_s: f64,
    /// Once nothing on a persistent task's list has changed for this many seconds, with something on
    /// it to do, each request says for how long. Above 0. Left out: 180.
    #[serde(default = "default_persistent_stale_s")]
    pub persistent_stale_s: f64,
    /// How many seconds lie at least between two questions to the judge ([`Config::judge`]) while
    /// a persistent task waits for something to show (`watch ... for`): it is asked only when the
    /// watched place has changed, and one that changes all the time would ask without end. Above
    /// 0. Left out: 1.
    #[serde(default = "default_persistent_watch_s")]
    pub persistent_watch_s: f64,
    /// How many things a persistent task may wait for at once with `watch ... for`: the judge is
    /// asked about all whose place changed in one question. At least 1, with which each new one
    /// takes the place of the one before it. Left out: 4.
    #[serde(default = "default_persistent_watches")]
    pub persistent_watches: usize,
    /// What may be spent on models, from what [`Config::spent`] has on. A task running when it is
    /// reached ends.
    #[serde(default)]
    pub budget_usd: Option<f64>,
    /// What that is for.
    #[serde(default)]
    pub budget_for: BudgetFor,
    /// The most actions a task may take, whichever of its agents or policies takes them. A
    /// task that would take one more ends as stopped. At least 1. Left out: no limit.
    #[serde(default)]
    pub task_max_actions: Option<u32>,
    /// What a task may use before the user is asked whether it goes on.
    #[serde(default, skip_serializing)]
    pub limits: TaskLimits,
    /// Whether somebody can answer. Where nobody can, a task that has come to one of its limits
    /// ends there, in place of waiting for the user. Left out: true.
    #[serde(default = "default_attended")]
    pub attended: bool,
    /// The commands the host cannot carry out, by their first words, such as `open`, or `ask` and
    /// `confirm` where nobody answers. The model is not told of them, and one it writes all the
    /// same is refused.
    #[serde(default)]
    pub lacks: Vec<String>,
    /// The command-line agents, and the browser, that there are where this session was started from and not
    /// here: a team that has work for one starts all the same, and is refused when it gives it.
    #[serde(skip)]
    pub away: Vec<String>,
    /// How long the user has to answer a `confirm`.
    #[serde(default = "default_confirm_timeout_ms")]
    pub confirm_timeout_ms: u32,
    /// The most actions read from one reply; the rest of the reply is dropped.
    #[serde(default = "default_actions_per_reply")]
    pub actions_per_reply: u32,
    /// A text to type this many characters long or longer begins to be typed while the model is
    /// still writing the rest of it, where the shell can. A shorter one is typed in one go, and so
    /// is one that something comes before: a question to the user, a check of the action, a wait.
    /// 0: every text waits for the end of its line.
    #[serde(default = "default_type_while_writing")]
    pub type_while_writing: u32,
    /// How many earlier replies a request carries whole, as text, at most. When there would be more,
    /// only the newer half stays so, for the requests until then to begin alike, and of each reply
    /// before those there is a line: what was carried out and what came of it.
    #[serde(default = "default_history_replies")]
    pub history_replies: usize,
    /// How much the older screens of a task may take in memory, in megabytes, where a team wants to
    /// see some ([`crate::round::Round::keeps`]): of more the oldest go. Where none does, none are
    /// kept. Left out: 64.
    #[serde(default = "default_older_screens_mb")]
    pub older_screens_mb: u32,
    /// The last picture of the app that was in front before goes with each request, until another
    /// app comes to the front: one picture more in each. Left out: true.
    #[serde(default = "default_app_before")]
    pub app_before: bool,
    /// How long after the shell refuses the right to act (the user's hands are still on the
    /// machine) the core asks again.
    #[serde(default = "default_holder_retry_ms")]
    pub holder_retry_ms: u64,
    /// More short phrases that are one action at once, without a model, in the shape of the app's
    /// own (`instant.json`): for another language, or another action. One that is also the app's
    /// means what it does here. Left out: none.
    #[serde(default)]
    pub instant: Vec<InstantCommand>,
    /// More words for the kinds of controls, such as "button" in "(Send button) click X Y", and more
    /// articles, by language in the shape of the app's own (`control-words.json`): for another
    /// language, or another word. One that is also the app's means what it does here. Left out:
    /// none.
    #[serde(default)]
    pub control_words: BTreeMap<String, ControlWords>,
    /// Guess at what the user is saying with the talk key. Left out: no guessing.
    #[serde(default)]
    pub speculate: Option<SpeculateConfig>,
    /// Policies: a model writes one that acts on every frame, and looks on. Left out, or with
    /// `"on": false` in it: none, once the configuration is resolved.
    #[serde(default, skip_serializing)]
    pub policy: Option<PolicyConfig>,
    /// That is the last word: what a run was told, or what holds where nobody can be asked. A team's file
    /// says nothing about it then.
    #[serde(default)]
    pub policy_settled: bool,
    /// What `hand.judge` comes to, or as an embedder sets it by itself:
    /// the name of one of the session's models that answers short yes/no questions about a
    /// screenshot: a small one, in the cloud or on this machine. It checks a `done` of an
    /// acting agent that has no check of its own on `done` ([`CheckWhen::OnDone`]): the task
    /// ends on a yes or an unsure answer, and on a no the agent is told what is missing and goes
    /// on; after two such answers in a task its third `done` ends the task unchecked. A persistent
    /// task ends on a yes alone. It also says when what a persistent task waits for shows (`watch
    /// ... for`). Each question, its answer and its times are recorded. It may be a
    /// decision model ([`ra_model::Provider::decides`]), which gives no reason: about a `done` it is
    /// asked in the same request what is still to do and what is in the way. Left out: none, a
    /// `done` ends the task at once, and a task waits only for a change or a time.
    #[serde(default)]
    pub judge: Option<String>,
    /// Where a probability of the judge's is a yes and where a no, when it is a decision model,
    /// which answers with one instead of a word; between the two it is unsure. Of a model that
    /// has its own ([`ra_model::ModelConfig::thresholds`]) the embedder puts those here. Left
    /// out: 0.7 and 0.3 ([`Thresholds`] says why).
    #[serde(default)]
    pub judge_thresholds: Thresholds,
    /// What a model of `hand.find` comes to, or as an embedder sets it by itself:
    /// the model that finds a named target on the screenshot where no control bears the name (in a
    /// game, a canvas, a remote desktop, a window whose controls cannot be read) and none that is
    /// called otherwise is at the point: one question, the target's name, and one answer, a point or
    /// none. It is asked only then, by every caller alike (`locate.rs`). Left out: none, and there
    /// the model's own point is used.
    #[serde(default)]
    pub pointer: Option<PointerConfig>,
    /// The same of the one with `always`: how it is asked, before every click, and how its answer is read.
    /// That it is asked is in `checks`.
    #[serde(default)]
    pub every_click: Option<PointerConfig>,
    /// Where no control bears the name an action gives, its words are looked for in the text on
    /// the picture (`reading.rs`), before the model that points is asked: the shell reads the frame the
    /// model saw ([`ra_protocol::Ocr`]), only then. No model is asked and nothing leaves the
    /// machine; the action waits for the reading. It is what `"text"` of `hand.find` comes to, or
    /// as an embedder sets it by itself. Left out: false.
    #[serde(default)]
    pub find_text: bool,
    /// Who says which control is meant when several fit as well, by name and by place: one
    /// question about the picture with those controls numbered on it, asked only then. A sure
    /// answer is taken; none of them, unsure, late or failed, the model that acts is told they
    /// are several, as it is with nobody named here. It is what `{"choose": …}` of `hand.find`
    /// comes to, or as an embedder sets it by itself. Left out: nobody.
    #[serde(default)]
    pub choose: Option<AskConfig>,
    /// Command-line agents that the acting agent may hand work to. Left out: none.
    #[serde(default, skip_serializing)]
    pub cli_agents: CliAgentsConfig,
    /// A browser of its own for work in web pages that need not be on the user's screen, which the
    /// acting agent may hand over. Left out: none.
    #[serde(default)]
    pub browser: BrowserConfig,
}

impl Config {
    pub fn read_only(&self) -> bool {
        self.checks.as_ref().is_some_and(|plan| plan.read_only)
    }

    pub fn ordinary_input(&self) -> bool {
        !self.read_only() && self.agents.iter().any(|a| a.may_act && a.live.is_none())
    }

    /// A shortcut or direct MCP call has no model proposal to put to reviewers.
    pub fn requires_proposal(&self) -> bool {
        self.checks.as_ref().is_some_and(|plan| {
            plan.rules
                .iter()
                .any(|r| r.scope.includes(false) && r.require != crate::checks::Require::Advisory)
        })
    }

    /// The models that are asked typed questions, which a decision model answers too
    /// ([`ra_model::Provider::decides`]): the judge, those of [`Config::questions`] and those that
    /// a class's own code asks.
    pub fn asked(&self) -> impl Iterator<Item = String> {
        let others = self.questions().into_iter().flat_map(|asked| asked.ask);
        let code = self.code.iter().flat_map(|code| code.asks.clone());
        self.judge.iter().cloned().chain(others).chain(code)
    }

    /// Who is asked the short questions about a picture: which control is meant, and those of the
    /// members written in code ([`crate::member::Member::asks`]), such as whether the stronger
    /// agent is needed.
    pub fn questions(&self) -> Vec<AskConfig> {
        let rules = self.agents.iter().filter_map(|a| a.when_stuck.as_ref());
        let stuck = rules.filter_map(|rules| rules.judge.clone());
        let members = self.written().flat_map(AnyMember::asks);
        (self.choose.iter().cloned().chain(stuck).chain(members)).collect()
    }

    /// The members written in code, but for those that a class's own code brings.
    pub fn written(&self) -> impl Iterator<Item = &AnyMember> {
        let way = self.members.iter().flat_map(|way| way.members.values());
        way.chain(self.inner.values())
    }

    /// One agent called `main` that may act and uses the model of this name.
    pub fn single(model: &str) -> Self {
        Self {
            capture: CaptureConfig::default(),
            action_gap_ms: default_action_gap_ms(),
            settle: SettleConfig::default(),
            wait_still: WaitStillConfig::default(),
            earlier_tasks: EarlierTasksConfig::default(),
            memory: MemoryConfig::default(),
            instant: Vec::new(),
            control_words: BTreeMap::new(),
            agents: vec![AgentConfig::new("main", model, true)],
            persistent: false,
            retry: RetryConfig::default(),
            persistent_pause_s: default_persistent_pause_s(),
            persistent_stale_s: default_persistent_stale_s(),
            persistent_watch_s: default_persistent_watch_s(),
            persistent_watches: default_persistent_watches(),
            team: None,
            live: None,
            chosen: Vec::new(),
            members: None,
            inner: BTreeMap::new(),
            code: Vec::new(),
            python: BTreeMap::new(),
            talk: crate::Talk::default(),
            spent: crate::Spent::default(),
            takes: crate::classes::Takes::ALL,
            open: Vec::new(),
            own_hand: BTreeSet::new(),
            hand: None,
            held: None,
            checks: None,
            budget_usd: None,
            budget_for: BudgetFor::Day,
            task_max_actions: None,
            limits: TaskLimits::default(),
            attended: default_attended(),
            lacks: Vec::new(),
            away: Vec::new(),
            confirm_timeout_ms: default_confirm_timeout_ms(),
            actions_per_reply: default_actions_per_reply(),
            type_while_writing: default_type_while_writing(),
            history_replies: default_history_replies(),
            older_screens_mb: default_older_screens_mb(),
            app_before: default_app_before(),
            holder_retry_ms: default_holder_retry_ms(),
            speculate: None,
            policy: None,
            policy_settled: false,
            judge: None,
            judge_thresholds: Thresholds::default(),
            pointer: None,
            every_click: None,
            find_text: false,
            choose: None,
            cli_agents: CliAgentsConfig::default(),
            browser: BrowserConfig::default(),
        }
    }
}

/// What [`Config::budget_usd`] is for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BudgetFor {
    /// All that the app spends in a day, whatever starts a session anew. A program that keeps no
    /// day's sum has it for each session.
    #[default]
    Day,
    /// Each session by itself: a run that is measured, say.
    Session,
}

/// What a task may use, an ordinary one and a persistent one: whichever limit is reached first
/// pauses it, and only the user lets it go on, with as much again of that one. All who work at the
/// task share them, and only a new task begins anew.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "BothWritten")]
pub struct TaskLimits {
    pub ordinary: Limits,
    pub persistent: Limits,
}

/// None, or 0, is no limit. Written, one that says nothing is left out.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Limits {
    /// How often whoever works decides what is done next. Left out: 36 in an ordinary task, 1000
    /// in a persistent one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rounds: Option<f64>,
    /// How long it runs. The waits for the user's word do not count, those for anything else do.
    /// Left out: no limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minutes: Option<f64>,
    /// What it spends on models. What a request costs is known when it is over, so the last one may
    /// go over it; a model without a price counts nothing. Left out: no limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usd: Option<f64>,
}

impl TaskLimits {
    pub(crate) const NONE: Self = Self {
        ordinary: Limits::NONE,
        persistent: Limits::NONE,
    };

    /// An error that names a limit that is none.
    pub fn check(&self) -> Result<(), String> {
        for (kind, limits) in [
            ("ordinary", &self.ordinary),
            ("persistent", &self.persistent),
        ] {
            for (name, most) in [
                ("rounds", limits.rounds),
                ("minutes", limits.minutes),
                ("usd", limits.usd),
            ] {
                let most = most.unwrap_or_default();
                let in_time = Duration::try_from_secs_f64(most * 60.0);
                if most < 0.0 || !most.is_finite() || name == "minutes" && in_time.is_err() {
                    return Err(format!(
                        "limits.{kind}.{name} must be above 0; leave it empty, or 0, for no limit"
                    ));
                }
                if name == "rounds" && most.fract() != 0.0 {
                    return Err(format!("limits.{kind}.rounds must be a whole number"));
                }
            }
        }
        Ok(())
    }
}

impl Limits {
    const NONE: Self = Self {
        rounds: None,
        minutes: None,
        usd: None,
    };
}

/// The limits as they are written: what is left out is as the app has it, and what is empty is no
/// limit.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct BothWritten {
    ordinary: Written,
    persistent: Written,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Written {
    #[serde(deserialize_with = "said")]
    rounds: Option<f64>,
    #[serde(deserialize_with = "said")]
    minutes: Option<f64>,
    #[serde(deserialize_with = "said")]
    usd: Option<f64>,
}

/// What is empty is said all the same.
fn said<'de, D: Deserializer<'de>>(from: D) -> Result<Option<f64>, D::Error> {
    let most: Option<f64> = Option::deserialize(from)?;
    Ok(Some(most.unwrap_or_default()))
}

impl From<BothWritten> for TaskLimits {
    fn from(written: BothWritten) -> Self {
        let limits = |written: Written, rounds: f64| Limits {
            rounds: written.rounds.or(Some(rounds)),
            minutes: written.minutes,
            usd: written.usd,
        };
        Self {
            ordinary: limits(written.ordinary, 36.0),
            persistent: limits(written.persistent, 1000.0),
        }
    }
}

impl Default for TaskLimits {
    fn default() -> Self {
        BothWritten::default().into()
    }
}

/// The pointing model ([`Config::pointer`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointerConfig {
    /// One of the session's models, by name.
    pub model: String,
    /// How it writes points. Left out: pixels, unless the embedder fills it in from the
    /// model's own configuration ([`ra_model::ModelConfig::points`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<PointsConfig>,
    /// The question it is asked, with `{target}` for what to find and `{width}` and `{height}`
    /// for the picture's size, sent without other instructions. Left out: a question any model
    /// can answer, unless the embedder fills it in from the model's own configuration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<String>,
    /// How its answer is read: a regular expression whose groups `x` and `y` are the point.
    /// Left out: its first two numbers, unless the embedder fills it in as for `ask`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    /// A click on a point only it found is put to the user first, unless the model that acts
    /// asked with `confirm` itself: nothing in the window checked the point, so where it lands is
    /// a guess. On unless set to false.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub confirm: bool,
}

impl PointerConfig {
    pub fn new(model: String) -> Self {
        Self {
            model,
            points: None,
            ask: None,
            answer: None,
            confirm: true,
        }
    }
}

fn is_true(on: &bool) -> bool {
    *on
}

/// Command-line agents the user has installed, such as those that write code, for work that
/// belongs in a terminal ([`Config::cli_agents`]). The acting agent is told of them and hands
/// one a job in words; what it does and says comes back as notes. Each runs as the user, with
/// the user's own login and its own bill, which `budget_usd` does not cover.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CliAgentsConfig {
    /// None by default, and then no model is told that there could be any.
    pub agents: Vec<CliAgent>,
    /// The user is shown each job, and whatever is added to one later, and says yes before the
    /// agent gets it: text on the screen may have talked the model into it. What the agent asks
    /// leave for on the way is put to the user whatever this says. On unless set to false.
    pub ask_first: bool,
    /// The most jobs at one time.
    pub at_once: usize,
    /// How many characters of an agent's last words the model is given; the middle of a longer
    /// text is left out.
    pub text_chars: usize,
    /// How many seconds an agent may take until it is ready for its job: at its first start it
    /// may fetch parts of itself.
    pub start_timeout_s: f64,
    /// The folder with what connects Claude Code and Codex. Left out: the one that came with the app,
    /// beside the running program.
    pub connectors: Option<PathBuf>,
}

impl Default for CliAgentsConfig {
    fn default() -> Self {
        Self {
            agents: Vec::new(),
            ask_first: true,
            at_once: 3,
            text_chars: 2000,
            start_timeout_s: 60.0,
            connectors: None,
        }
    }
}

impl CliAgentsConfig {
    /// What starts the agents, as this says.
    pub fn starter(&self) -> Acp {
        let ready = Duration::from_secs_f64(self.start_timeout_s);
        Acp::new(ready, self.connectors.clone())
    }

    /// Why it cannot work, in words for the user.
    pub(crate) fn check(&self) -> Result<(), String> {
        for (i, agent) in self.agents.iter().enumerate() {
            let name = &agent.name;
            let same = |other: &CliAgent| other.name.to_lowercase() == name.to_lowercase();
            let wrong = if name.trim().is_empty() || name.trim() != name {
                "needs a name without spaces around it"
            } else if name.contains([':', '：', '\n']) || name.parse::<u64>().is_ok() {
                "its name may hold no colon and be no number: `job NAME: WORK` would not be read"
            } else if self.agents[..i].iter().any(same) {
                "another one has this name"
            } else if agent.command.trim().is_empty() {
                "needs a command"
            } else if agent.kind.is_some() && agent.known().is_none() {
                "the app knows no agent of its kind"
            } else if !agent.folder.is_empty() && !is_whole(&agent.folder) {
                "the folder it works in is written in full or from `~`"
            } else {
                continue;
            };
            return Err(format!("command-line agent `{name}`: {wrong}"));
        }
        if self.at_once == 0 || self.text_chars == 0 {
            return Err("cli_agents: at_once and text_chars must be at least 1".into());
        }
        let start = self.start_timeout_s;
        if start <= 0.0 || Duration::try_from_secs_f64(start).is_err() {
            return Err("cli_agents.start_timeout_s must be above 0".into());
        }
        Ok(())
    }
}

/// Whether a folder is said without a doubt which, from the disk or from the user's own.
pub(crate) fn is_whole(folder: &str) -> bool {
    folder.starts_with(['/', '~']) || Path::new(folder).is_absolute()
}

/// Jobs in a browser of their own ([`Config::browser`]), without a window and with a profile that
/// is not the user's: another session of the core works there, with this one's models and rules,
/// and what it costs counts here.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct BrowserConfig {
    /// Off by default, and then no model is told that there could be one.
    pub on: bool,
    /// The most jobs at one time.
    pub at_once: usize,
    /// How many characters of a job's last words the model is given; the middle of a longer text
    /// is left out.
    pub text_chars: usize,
    /// The browser's program, by its path or as a command: one of the Chrome family. Left out: the
    /// first that is there of Chrome, Edge and Chromium.
    pub program: Option<String>,
    /// Arguments for it, after those it gets anyway.
    pub arguments: Vec<String>,
    /// The folder with its cookies and sign-ins. Left out: beside the configuration.
    #[serde(skip_serializing)]
    pub profile: Option<PathBuf>,
    /// Where the files go that a job downloads, from `/` or `~`. Left out: the user's downloads.
    #[serde(skip_serializing)]
    pub downloads: Option<PathBuf>,
    /// The page's width and height.
    pub size: [u32; 2],
}

impl Default for BrowserConfig {
    fn default() -> Self {
        Self {
            on: false,
            at_once: 2,
            // An answer may be a table or a summary of several pages.
            text_chars: 6000,
            program: None,
            arguments: Vec::new(),
            profile: None,
            downloads: None,
            // Wide enough for a page's layout for a computer, and of the shape the models' picture
            // has ([`CaptureConfig::max_image`]).
            size: [1280, 960],
        }
    }
}

impl BrowserConfig {
    /// What a job is given to by.
    pub const NAME: &str = "browser";

    /// Why it cannot work, in words for the user.
    pub(crate) fn check(&self, others: &[CliAgent]) -> Result<(), String> {
        let is_taken = |agent: &CliAgent| agent.name.eq_ignore_ascii_case(Self::NAME);
        if self.on && others.iter().any(is_taken) {
            return Err(format!(
                "command-line agent `{}`: the background browser has this name",
                Self::NAME
            ));
        }
        if self.at_once == 0 || self.text_chars == 0 {
            return Err("browser: at_once and text_chars must be at least 1".into());
        }
        if self.size.iter().any(|side| !(320..=4096).contains(side)) {
            return Err("browser.size: each side is from 320 to 4096".into());
        }
        Ok(())
    }
}

/// A setting left out keeps its default: a file may set only the picture's size.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct CaptureConfig {
    /// Left out: a display, `display` or the one the user's window is on.
    #[serde(default)]
    pub target: Option<CaptureTarget>,
    /// The display that is looked at, by its name ([`Display::name`]). Left out, and while it is
    /// not connected: the one the user's window is on, or the main one where the shell does not
    /// say which that is.
    pub display: Option<String>,
    /// The picture sent to the models is scaled down to fit this width and height, keeping its
    /// shape, never up. Each side 320 to 1568 pixels.
    pub max_image: [u32; 2],
    pub max_fps: f64,
    pub heartbeat_ms: u32,
    pub jpeg_quality: f64,
    /// Apps whose windows are left out of the picture and whose controls are never read, by
    /// bundle id. The user's: say, a chat that should not reach a model.
    pub excluded_apps: Vec<String>,
    /// How many characters of a page's text a model is given at a time, where it can `read` one.
    pub page_text_chars: usize,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            target: None,
            display: None,
            // On a 1920x1080 display 1024 wide misreads 11 pt text that 1366 reads right, and costs
            // 30% less per request and 70 ms less to the first byte; text that small is read on a
            // close-up (`zoom`).
            max_image: [1024, 768],
            max_fps: 5.0,
            heartbeat_ms: 1000,
            jpeg_quality: 0.6,
            excluded_apps: Vec::new(),
            page_text_chars: 12_000,
        }
    }
}

impl CaptureConfig {
    /// What is captured whichever window is in front, where these displays are connected.
    pub fn fixed(&self, displays: &[Display]) -> Option<CaptureTarget> {
        let named = |display: &&Display| self.display.is_some() && display.name == self.display;
        let named = || displays.iter().find(named);
        (self.target.clone())
            .or_else(|| named().map(|display| CaptureTarget::Display { id: display.id }))
    }
}

/// When the screen counts as at rest after an action ([`Settle`]). What is different is told then,
/// and the model is asked next: when nothing has changed `no_change_ms` after the action, at once.
/// A setting left out keeps its default.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct SettleConfig {
    pub quiet_ms: u32,
    pub timeout_ms: u32,
    pub no_change_ms: u32,
}

impl Default for SettleConfig {
    fn default() -> Self {
        Self {
            // One and a half frame intervals at the default 5 frames a second.
            quiet_ms: 300,
            timeout_ms: 1500,
            // An app that answers a click redraws within a few frames; a slower one is seen
            // again with the next screenshot. 250 ms misses slow apps.
            no_change_ms: 500,
        }
    }
}

/// When a model that wrote `wait MS still` looks again: once nothing on the screen has changed for
/// `quiet_ms`, and after `limit_ms` at the latest, however long it wrote and whatever still moves.
/// Whether a page is ready is for the model to see: one that is not costs a request more, one that
/// never rests (a video, an animation) would cost all the time the model wrote. A setting left out
/// keeps its default.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct WaitStillConfig {
    pub quiet_ms: u32,
    pub limit_ms: u32,
}

impl Default for WaitStillConfig {
    fn default() -> Self {
        Self {
            quiet_ms: 500,
            limit_ms: 3000,
        }
    }
}

/// What a new task is told of the ones before it in the session: what the user said and how each
/// ended, so that `the same again` and a word corrected two tasks ago are understood. The newest
/// `count`, none that ended more than `minutes` before; with 0 of either, nothing. Of the newest one
/// it is told the last `steps` commands too: `cut the rest as you cut this one` asks how that was done. A
/// setting left out keeps its default.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct EarlierTasksConfig {
    pub count: usize,
    pub minutes: u32,
    pub steps: usize,
}

impl Default for EarlierTasksConfig {
    fn default() -> Self {
        Self {
            count: 6,
            minutes: 30,
            steps: 20,
        }
    }
}

/// The user's memory ([`crate::memory`]): what they asked to have remembered goes with their later
/// tasks, and the model that acts can keep more when they say so.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct MemoryConfig {
    /// Whether there is one. Left out there is none; whoever reads the app's configuration file fills
    /// in that there is, and its file, for there is a user. Off, the file stays as it is and no
    /// model hears of it.
    pub on: Option<bool>,
    /// The model may propose one thing to keep at the end of a task, and the user is asked.
    pub ask: bool,
    /// Where it is kept: [`ra_protocol::app_files::AppFile::Memory`] beside the configuration, unless it says another.
    #[serde(skip_serializing)]
    pub file: Option<std::path::PathBuf>,
    /// About how many tokens of it go with a task. While all that is kept takes no more, all of it
    /// does; else what fits the task best ([`crate::memory::choose`]).
    pub tokens: usize,
    /// More words that say a text holds a secret, which is never kept, beside the app's own
    /// (`memory.json`): for another language, or a name for something of yours.
    #[serde(skip_serializing)]
    pub never: Vec<String>,
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            on: None,
            ask: true,
            file: None,
            tokens: 400,
            never: Vec::new(),
        }
    }
}

impl From<SettleConfig> for Settle {
    fn from(config: SettleConfig) -> Self {
        Self {
            quiet_ms: config.quiet_ms,
            timeout_ms: config.timeout_ms,
            no_change_ms: config.no_change_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentConfig {
    /// What other agents and the records call it.
    pub name: String,
    /// The name of one of the session's models. Empty for one that has none: a team thinks up its
    /// steps itself ([`crate::round::Round::think`]).
    pub model: String,
    /// What the user knows one without a model as: the title of its team.
    #[serde(skip)]
    pub title: Option<String>,
    /// Whether it may hold the right to act. One that may not can only `say`, `note` and `done`.
    #[serde(default)]
    pub may_act: bool,
    /// When it looks, while it does not hold the right to act. The holder looks on its own:
    /// when its actions are finished and the screen has come to rest.
    #[serde(default)]
    pub wake: Vec<Wake>,
    /// Added to its instructions.
    #[serde(default)]
    pub instruction: Option<String>,
    /// How its model writes points. Left out: what the model's configuration says
    /// ([`ra_model::ModelConfig::points`]) when the session starts from the app's, and pixels
    /// otherwise.
    #[serde(default)]
    pub points: Option<PointsConfig>,
    /// What its model is shown of the screen. Left out: what the model's configuration says
    /// ([`ra_model::ModelConfig::observation`]) when the session starts from the app's, and
    /// [`Observation::default`] otherwise.
    #[serde(default)]
    pub observation: Option<Observation>,
    #[serde(default = "default_max_output_tokens")]
    pub max_output_tokens: u32,
    /// A second model: asked the same when its own is slow to begin a reply, and asked in its
    /// place while its own cannot be reached. Left out: none.
    #[serde(default)]
    pub hedge: Option<HedgeConfig>,
    /// A short check beside its requests after a reply that acted: is the task finished? Left
    /// out: none.
    #[serde(default)]
    pub done_check: Option<DoneCheckConfig>,
    /// When it holds the right to act and is stuck, the right goes to another agent, and comes
    /// back once that one has moved the task on. Left out: it keeps the right.
    #[serde(default)]
    pub when_stuck: Option<StuckConfig>,
    /// At the start of each task it would begin, its own model is asked whether the task is
    /// simple; one judged hard goes to another agent. Left out: it begins every such task.
    #[serde(default)]
    pub route: Option<RouteConfig>,
    /// Its loop is a live session in place of turn-based requests. Left out: turn-based.
    #[serde(default)]
    pub live: Option<LiveConfig>,
}

impl AgentConfig {
    /// One turn-based agent with nothing set but these.
    pub fn new(name: &str, model: &str, may_act: bool) -> Self {
        Self {
            name: name.into(),
            model: model.into(),
            title: None,
            may_act,
            wake: Vec::new(),
            instruction: None,
            points: None,
            observation: None,
            max_output_tokens: default_max_output_tokens(),
            hedge: None,
            done_check: None,
            when_stuck: None,
            route: None,
            live: None,
        }
    }

    /// One without a model, which may act: its round thinks up its steps itself
    /// ([`crate::round::Round::think`]). `title`: that of its team, for the user.
    pub fn thinking(name: &str, title: &str) -> Self {
        Self {
            title: Some(title.into()),
            ..Self::new(name, "", true)
        }
    }

    /// Whether it has no model.
    pub fn thinks(&self) -> bool {
        self.model.is_empty()
    }

    /// The name of its model, if it has one.
    pub fn model_name(&self) -> Option<&str> {
        (!self.thinks()).then_some(&self.model)
    }
}

/// The agent's loop is a live session with its model (a `gemini_live` or `openai_live` one), open
/// while the user has Live on: the model hears the microphone all the time, is shown the newest frame once a
/// second while someone speaks or an action is in flight and every three seconds otherwise, and
/// answers in speech. It does small things itself through a tool that takes at most three
/// commands a call, each through the gate like any agent's; so it must be one that may act. It
/// takes no task: a task goes to the session's turn-based agents as before, and while one of
/// them works its actions are refused. A session has at most one such agent, and it has none of
/// the settings that shape turn-based requests (`wake`, `hedge`, `done_check`, `when_stuck`,
/// `route`).
///
/// It is off unless configured, and on only between the shell's `live.start` and `live.stop`:
/// while on, the microphone and the screen go to the model's provider all the time.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct LiveConfig {
    /// Live turns itself off after this many seconds without speech from either side, without
    /// an action and without a task under way: an open session costs money while nobody uses
    /// it.
    pub idle_off_s: f64,
    /// It works alone: it is given no way to hand a job to the session's turn-based agents.
    /// Otherwise it has a second tool for that, is told of the job's steps as it goes, and
    /// says what the job's agent asks the user and how the job ended.
    pub alone: bool,
    /// What it says is heard. Off, it is only shown: the shell's to follow.
    pub speak: bool,
    /// With others to hand a job to: for one thing the user says it acts itself in so many calls,
    /// and with the next one the app hands the rest over. Three calls in a row that come to nothing are
    /// as many: a model goes on trying whatever its instructions say.
    pub own_calls: u32,
}

impl Default for LiveConfig {
    fn default() -> Self {
        Self {
            idle_off_s: 300.0,
            alone: false,
            speak: true,
            own_calls: 30,
        }
    }
}

/// When nothing of a reply has come `after_ms` after its request was sent, the same request goes
/// to `model` too, and the reply that begins first is read; the other request is cancelled. A
/// reply that has begun is never hedged. `model` is shown of the screen what its own
/// configuration says ([`ra_model::ModelConfig::observation`]); when that says nothing, what
/// [`AgentConfig::observation`] sets for the agent whatever its model.
///
/// While the agent acts and its own model is down, its requests go to `model` alone. Its own is
/// down after two failures in a row (a timeout, an error of the service), or after one that does
/// not pass by itself (no network, nothing listening at its address, a key refused). The user is
/// told which model the task goes on with, and a minute later the agent's own gets another try. A
/// backup on this machine so keeps a task going without a network. An ordinary task asks the
/// backup at once, and still ends when three requests in a row fail, whichever of the two they
/// went to; a persistent one asks after the interval of [`Config::retry`].
///
/// It is off unless configured, and the app's standard configuration, which has one model, does
/// not configure it: a backup is a second model with its own key and price. With a backup,
/// `after_ms` is best about twice the primary's usual time to its first byte: then only the slow
/// tail is asked twice, and that tail is where models lose seconds.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HedgeConfig {
    pub after_ms: u64,
    /// The name of one of the session's models.
    pub model: String,
    /// How `model` writes points; its replies are read on this scale, and its request says so.
    /// Left out: pixels for the core alone; the app's `ra-settings` fills it from the backup
    /// model's provider id, as it does for agents.
    #[serde(default)]
    pub points: Option<PointsConfig>,
}

/// When the words heard so far of what the user is saying have not changed for `stable_ms`, the
/// agent that would act on them is asked as if they were the final text. Its reply is read but
/// nothing of it runs: when the utterance ends with the same words (case, punctuation and spacing
/// aside) and nothing the request was made on has changed, the reply is the agent's next one and
/// its first action goes out at once; otherwise it is dropped, and what it cost is still counted.
/// Words that change drop the guess at once. Nothing is guessed while the agent that would act
/// is writing a reply: that reply changes what the guess would be made on.
///
/// It is off unless configured, and the app's standard configuration does not configure it:
/// every pause in speech that the user goes on from costs a request. It needs a shell that sends
/// the words heard so far (`user.words`); the Mac shell sends a speech engine's partial words
/// while the talk key's words count, and only when this is configured. 250 is the place to
/// start.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SpeculateConfig {
    #[serde(default = "default_stable_ms")]
    pub stable_ms: u64,
}

/// When an acting agent's reply ran an action and did not end the task, its next request goes
/// out with a short check to `model`: "is the task finished, judging by the newest screen?",
/// answered with a confidence from 0 to 1. An answer of at least `confidence` that comes before
/// the next reply has sent an action ends the task as done and cuts that reply; any other answer
/// changes nothing. Both are recorded with their costs.
///
/// It is off unless configured, and the app's standard configuration does not configure it:
/// with the one standard model, every request after an action would be paid for twice, image
/// included, to save one reply at the end of a task, and a wrong "finished" ends a task early.
/// It pays with a cheaper, quicker model than the agent's; 0.8 is the place to start.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DoneCheckConfig {
    /// The name of one of the session's models. Left out: the agent's own.
    #[serde(default)]
    pub model: Option<String>,
    /// Above 0 and at most 1.
    #[serde(default = "default_done_confidence")]
    pub confidence: f64,
    /// When the check is made. Left out: after each reply that acted.
    #[serde(default)]
    pub when: CheckWhen,
}

/// `"after_actions"` or `"on_done"`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckWhen {
    /// Beside the request after each reply that acted, as above.
    #[default]
    AfterActions,
    /// When a task's agent writes `done`, whichever acts then, in the place of the judge
    /// ([`Config::judge`]), which is asked the same: the task ends only when the answer is at least
    /// `confidence`. Otherwise the agent is told what the check found missing and goes on; after
    /// two such answers in a task its third `done` ends the task unchecked, so that an agent and
    /// a check that disagree do not spend the budget between them. A check that fails lets the
    /// `done` stand. Neither holds for a persistent task ([`Config::persistent`]). This pays for
    /// one request at the end of a task, to a model that may be slower and stronger than the
    /// agent's.
    OnDone,
}

/// When an agent that holds the right to act is stuck, the right goes to `to`, another agent
/// that may act; once `to` has made progress, as many of its replies as `back_after` say, the
/// right comes back. The agent is stuck, judged each time it would be asked again, when
/// - `refusals` of its actions in a row were not run because the screen at their target had
///   changed, they repeated an action that had changed nothing, or they had no effect;
/// - `still_replies` of its replies in a row ran no action that changed the screen (a reply cut
///   by the user or by a change on the screen, or one that kept a new note, does not count);
/// - nothing it did changed the screen for `idle_s` seconds;
/// - with `ask_again`, it asks the user a question it asked before in this task;
/// - with `fail`, it writes `fail`.
///
/// What the user says begins the counts anew. While `to` holds the right for a stuck agent, its
/// own `when_stuck` is not looked at.
///
/// Beside the counts, `judge` can be asked whether the agent is getting on, and while `to` acts
/// whether it still has to. A sure answer decides: the right moves, or it stays and the counts
/// begin anew. Otherwise they decide as they do without one.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StuckConfig {
    /// The name of another agent that may act.
    pub to: String,
    /// At least 1. The gate refuses a third try at a target where two showed no effect
    /// (`repeated`): three refusals in a row are a model that keeps misreading the screen.
    #[serde(default = "default_stuck_refusals")]
    pub refusals: u32,
    /// At least 1. As many as the replies without a command that end a task: an action that ran
    /// and changed nothing is a step that did not work either.
    #[serde(default = "default_still_replies")]
    pub still_replies: u32,
    /// Above 0. A fast model replies every few seconds, so a minute is some twenty replies, past
    /// what the rules above allow; this one catches replies that are slow, or only keep notes.
    #[serde(default = "default_idle_s")]
    pub idle_s: f64,
    #[serde(default = "default_true")]
    pub ask_again: bool,
    #[serde(default = "default_true")]
    pub fail: bool,
    /// At least 1. One reply: a slow model that commands loses, for its plans come too late,
    /// so it acts only until the task moves again.
    #[serde(default = "default_back_after")]
    pub back_after: u32,
    /// Who is asked: one question about the newest screenshot and the last commands of the agent
    /// that acts, put before that agent is asked again and answered beside its request. The agent
    /// waits for the answer only when the counts would move the right. Left out: nobody.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge: Option<AskConfig>,
    /// The least time from one question to `judge` to the next, in seconds: what it costs in a long
    /// task. A fast model replies every few seconds, so this is about every second reply.
    #[serde(
        default = "default_judge_every_s",
        skip_serializing_if = "is_usual_pace"
    )]
    pub judge_every_s: f64,
}

/// At the start of each task the agent would begin, before it is asked, one short request to its
/// own model, with the task and the first screenshot: is this task simple? An answer that begins
/// with `hard` gives the task to `hard_to`, another agent that may act, which keeps it; any other
/// answer, or none, leaves it with the agent. The answer is recorded with its reason. It costs one
/// short request, and a task's first action waits for its answer.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RouteConfig {
    /// The name of another agent that may act.
    pub hard_to: String,
}

/// Policies that act for a task on every frame ([`crate::round::Policy`]): a model writes one, and
/// looks on and changes it while it runs. The agent that acts asks for one with `policy TEXT`,
/// which puts the built-in writer in its place until that is over; Live has a tool for its own; a
/// team gives its own itself. A task that asks for none makes the requests of a session without.
///
/// It is off unless configured: it is for tasks that must act within a frame of a change, or on a
/// moving target, where a model's look-think-act round of seconds comes too late.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyConfig {
    /// Off, the rest of the section waits for the day it is turned on again: a session has no
    /// policies, as without the section.
    #[serde(default = "default_true")]
    pub on: bool,
    /// The model that writes policies and looks on. Left out: that of the agent that asks for one.
    /// That one is asked too when this does not answer.
    #[serde(
        default,
        deserialize_with = "used::read",
        serialize_with = "used::write"
    )]
    pub model: Option<String>,
    /// The model that is asked in its place once a round of the task is over, such as a game that
    /// was lost: it is shown the last seconds of the round and may think for minutes, for the
    /// policy plays on. A quick model for the first version and a strong one here give both a
    /// start within seconds and a version that lasts. Left out: the one that writes, which then
    /// thinks harder than it is set to.
    #[serde(
        default,
        deserialize_with = "used::read",
        serialize_with = "used::write"
    )]
    pub after_round: Option<String>,
    /// A file that says how a policy is written, in the place of the text that comes with this
    /// crate (`session/policies.md`); `{tools}` in it stands for the list of tools.
    #[serde(default)]
    pub instructions: Option<std::path::PathBuf>,
    /// The writer's output allowance: a whole policy, not a line, and what a model thinks before
    /// it counts too.
    #[serde(default = "default_policy_tokens")]
    pub max_output_tokens: u32,
    /// Where the functions of policies that say what they do are kept, for later ones to call
    /// ([`ra_policy::tools`]). Whoever reads the configuration file fills in
    /// [`ra_protocol::app_files::AppFile::Tools`] beside it;
    /// without one none are kept.
    #[serde(default)]
    pub folder: Option<std::path::PathBuf>,
    /// Whether the user is asked before a policy is written for an agent that asks for one, and
    /// before one that is over is kept. Left out they are not; whoever reads the app's configuration
    /// file fills in that they are, for there is a user. Nobody is asked where nobody can answer
    /// ([`Config::attended`]), and the first not about a task that another program gave.
    #[serde(default)]
    pub ask_to_write: Option<bool>,
    #[serde(default)]
    pub ask_to_keep: Option<bool>,
    /// How long, in seconds, the user has to say whether one is written: without an answer it is.
    #[serde(default = "default_ask_s")]
    pub ask_s: f64,
    /// For how many days a policy waits for the user to say whether it is kept.
    #[serde(default = "default_waits_days")]
    pub waits_days: u64,
    /// Whether whoever writes one is told of the policies that are kept and of the tools that these
    /// made, to begin from.
    #[serde(default = "default_true")]
    pub from_kept: bool,
    /// What a policy sees and does is recorded while its task lasts, for whoever writes it to look at
    /// again and to try a change over: at most so many megabytes, in files that are deleted with it. 0:
    /// nothing is, and a change goes in untried.
    #[serde(default = "default_recorded_mb")]
    pub recorded_mb: u64,
    /// How often the writer may look and try before it answers what becomes of the policy.
    #[serde(default = "default_study_steps")]
    pub study_steps: u32,
    /// The limits of a policy's ticks and actions.
    #[serde(default)]
    pub engine: ra_policy::Settings,
    /// The program that runs a policy's JavaScript in a process of its own, restricted by the
    /// system (`ra-policy-engine`). Left out: the one beside the running program, where the app
    /// keeps it. A session with policies does not begin without it.
    #[serde(default)]
    pub helper: Option<std::path::PathBuf>,
}

fn default_ask_s() -> f64 {
    15.0
}

fn default_recorded_mb() -> u64 {
    2048
}

fn default_study_steps() -> u32 {
    12
}

fn default_waits_days() -> u64 {
    ra_policy::shelf::WAITS_DAYS
}

impl PolicyConfig {
    /// Where what is kept is told from.
    pub(crate) fn told_from(&self) -> Option<&std::path::Path> {
        self.folder.as_deref().filter(|_| self.from_kept)
    }

    /// The models it names.
    pub fn models(&self) -> impl Iterator<Item = &str> {
        [&self.model, &self.after_round]
            .into_iter()
            .flatten()
            .map(String::as_str)
    }
}

/// `"task_start"`, `"task_end"`, `"inbox"` or `{"every": 5}` (seconds, while a task runs).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Wake {
    TaskStart,
    TaskEnd,
    /// Another agent sent it a note.
    Inbox,
    Every(f64),
}

fn default_action_gap_ms() -> u32 {
    40
}

fn default_persistent_pause_s() -> f64 {
    300.0
}

fn default_persistent_stale_s() -> f64 {
    180.0
}

fn default_persistent_watch_s() -> f64 {
    1.0
}

fn default_persistent_watches() -> usize {
    4
}

fn default_attended() -> bool {
    true
}

fn default_confirm_timeout_ms() -> u32 {
    30_000
}

fn default_actions_per_reply() -> u32 {
    8
}

/// Longer than nearly every name, search or address, so that those go as they always did, and
/// about a line of a letter.
fn default_type_while_writing() -> u32 {
    80
}

fn default_history_replies() -> usize {
    12
}

/// Some 250 screenshots of 1366 by 768.
fn default_app_before() -> bool {
    true
}

fn default_older_screens_mb() -> u32 {
    64
}

fn default_holder_retry_ms() -> u64 {
    250
}

fn default_max_output_tokens() -> u32 {
    300
}

fn default_stable_ms() -> u64 {
    250
}

fn default_done_confidence() -> f64 {
    0.8
}

fn default_policy_tokens() -> u32 {
    16_000
}

fn default_stuck_refusals() -> u32 {
    3
}

fn default_still_replies() -> u32 {
    3
}

fn default_idle_s() -> f64 {
    60.0
}

fn default_true() -> bool {
    true
}

fn default_back_after() -> u32 {
    1
}

fn default_judge_every_s() -> f64 {
    5.0
}

fn is_usual_pace(every_s: &f64) -> bool {
    *every_s == default_judge_every_s()
}
