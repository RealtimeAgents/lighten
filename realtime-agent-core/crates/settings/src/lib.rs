//! What the app's configuration file holds, and what Settings asks and changes in it.
//!
//! A session reads the file as [`AppConfig`] and starts from what [`AppConfig::setup`] makes of it. What
//! Settings asks and changes goes through [`settings`], one question in JSON at a time, for every app.
//! Nothing here runs a session: that is `ra-embed`, which is built on this.

mod catalogue;
mod change;
mod check;
mod cli_agents;
mod entry;
mod fits;
mod kept;
mod memory;
mod models;
mod offers;
mod python;
mod team;
mod voices;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

use ra_core::classes::Chosen;
use ra_core::member::AnyMember;
use ra_core::{BrowserConfig, BudgetFor, Config, PolicyConfig, Records, Setup, Spent, SystemClock};
use ra_gate::Settings;
use ra_model::{
    Archive, ChatGpt, Effort, LiveSession, LiveSetup, Model, ModelConfig, Observation,
    PointsConfig, Provider, Reply, Request, RigModel, SecretStore,
};
use ra_protocol::app_files::{self, AppFile};
use ra_words::{Wording, say};
use serde::Deserialize;

pub use crate::catalogue::{Switched, account_keys, known as known_models, new_entry, use_sign_in};
pub use crate::check::{ModelCheck, check_model};
pub use crate::python::keeps as keeps_python;
pub use crate::team::settings;

/// The app's configuration file.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppConfig {
    pub models: Vec<ModelConfig>,
    pub session: Config,
    #[serde(default)]
    pub gate: GateConfig,
    /// Where each session's records go, as `session-TIME.jsonl`, or `session-TIME-2.jsonl` and on
    /// when a session that started in the same second has that name: a name alone is a folder beside
    /// what else the app keeps ([`app_files::records`]). Left out: nothing is kept.
    #[serde(default)]
    pub records_dir: Option<PathBuf>,
    /// Keep, beside the records, the frame each action was decided on and the one its result was
    /// judged on, as JPEGs: for debugging, since they show what was on the screen.
    #[serde(default)]
    pub save_frames: bool,
    /// Keep every model request and response beside the records, keys hidden, images as hashes.
    #[serde(default)]
    pub save_requests: bool,
    /// A session's records, with what is kept beside them, are removed this many days after its
    /// last one, when another session starts; 0 keeps them for ever.
    #[serde(default = "records_keep_days")]
    pub records_keep_days: u32,
    /// The records of all sessions together take at most this many MB when a session starts: the
    /// oldest sessions go first, and the one that starts never, nor one still being written; 0
    /// sets no limit.
    #[serde(default = "records_max_mb")]
    pub records_max_mb: u32,
    /// Keep, beside the records, all that a policy was given and did at each of its steps, to replay it
    /// step by step (`ra_policy::replay`): 200 KB a second and more before they are compressed. Without
    /// it the records say which versions there were, what each round scored, why it was changed and when
    /// it was over.
    #[serde(default)]
    pub save_policy_steps: bool,
    /// Those steps take at most this many MB for all sessions together: past that the oldest of them go,
    /// and nothing else; 0 sets no limit.
    #[serde(default = "policy_steps_max_mb")]
    pub policy_steps_max_mb: u32,
    /// How speech becomes text. The shell reads it; this library reads `live.speak` alone.
    #[serde(default)]
    pub voice: Option<serde_json::Value>,
    /// Where the shell keeps the models' keys and the ChatGPT sign-in, `"keychain"` or `"file"`.
    /// The shell reads it; this library does not.
    #[serde(default)]
    pub secrets: Option<serde_json::Value>,
    /// Whether other apps may control this computer through MCP: the shell opens its socket only then.
    /// Off unless the user turns it on.
    #[serde(default)]
    pub mcp: bool,
    /// Whether what is typed into a terminal counts as the user's own word. The shell reads it and
    /// says so (`ShellEvent::TerminalAnswers` of `ra-embed`); this library does not read it.
    #[serde(default)]
    pub terminal_answers: bool,
    /// Whether the app looks for a newer version of itself now and then. The shell reads it; this
    /// library does not.
    #[serde(default = "looks_for_updates")]
    pub look_for_updates: bool,
    /// Whether an iPhone that was paired may watch and give tasks, `{"on": true, ...}`. The shell
    /// reads it; this library does not.
    #[serde(default)]
    pub phone: Option<serde_json::Value>,
    /// The shell's hot keys, `{"start": "shift+command+space", ...}`. The shell reads it; this library
    /// does not.
    #[serde(default)]
    pub hotkeys: Option<serde_json::Value>,
    /// The avatar and the blue cursor the shell draws while a task runs, `{"avatar_shown": "always", ...}`.
    /// The shell reads it; this library does not.
    #[serde(default)]
    pub appearance: Option<serde_json::Value>,
    /// Which models of the user's accounts stand in the menus of Settings, where that is not as the app
    /// has it.
    #[serde(default)]
    pub catalogue: Option<Switched>,
    /// Which of the shell's own questions before an action the user switched off,
    /// `{"ask": {"terminal": false, ...}}`, and more words and apps it goes by (`ask_first`,
    /// `password_managers`). The shell reads it; this library does not.
    #[serde(default)]
    pub safety: Option<serde_json::Value>,
}

fn records_keep_days() -> u32 {
    30
}

fn records_max_mb() -> u32 {
    10 * 1024
}

fn policy_steps_max_mb() -> u32 {
    200
}

fn looks_for_updates() -> bool {
    true
}

/// Other places where a session may say who does the tasks, which are not read.
const BEFORE: [&str; 4] = ["presets", "arrangement", "team.normal", "team.live"];

/// Why a configuration with this `session` does not read: `why`, or that it is one of before, and
/// what the user can do.
fn unread(session: &serde_json::Value, why: String) -> Wording {
    let there = |place: &&str| {
        let mut parts = place.split('.');
        parts.try_fold(session, |at, part| at.get(part)).is_some()
    };
    match BEFORE.iter().copied().find(|place| there(place)) {
        Some(place) => say!("start.old_config", setting = format!("session.{place}")),
        None => why.into(),
    }
}

impl AppConfig {
    /// The configuration file at `path`. How its models work together may be said in files beside
    /// it (`session.team`).
    pub fn read(path: &Path) -> Result<Self, String> {
        let wrong = |e: String| format!("{}: {e}", path.display());
        let text = std::fs::read(path).map_err(|e| wrong(e.to_string()))?;
        let config = Self::parse(&text).map_err(|e| wrong(e.shown()))?;
        Ok(config.at(path))
    }

    /// The configuration in `text`, or why it does not read.
    pub fn parse(text: &[u8]) -> Result<Self, Wording> {
        serde_json::from_slice(text).map_err(|error| {
            let whole: serde_json::Value = serde_json::from_slice(text).unwrap_or_default();
            unread(&whole["session"], error.to_string())
        })
    }

    /// `config` as it would be read from a file at `path`: a shell that changes a part of the
    /// configuration for one run writes no file for it.
    pub fn of(config: serde_json::Value, path: &Path) -> Result<Self, String> {
        let read = Self::deserialize(&config);
        let read = read.map_err(|e| unread(&config["session"], e.to_string()).shown())?;
        Ok(read.at(path))
    }

    fn at(mut self, path: &Path) -> Self {
        if let Some(records) = &mut self.records_dir {
            *records = app_files::records(records, path);
        }
        if self.session.team.is_some() || self.session.live.is_some() {
            let in_use = self.session.team.get_or_insert_default();
            in_use
                .folder
                .get_or_insert_with(|| AppFile::Teams.beside(path));
        }
        if let Some(policy) = &mut self.session.policy {
            files_beside(policy, path);
        }
        browser_beside(&mut self.session.browser, path);
        self.session.memory = memory::beside(self.session.memory, path);
        self
    }

    /// For a session of the user's own: what it spends goes into the app's sums of the day and
    /// the month, and its budget is for the day unless that says otherwise
    /// ([`BudgetFor`]).
    pub fn of_the_user(mut self) -> Self {
        let names = self.session.team.as_ref();
        if let Some(folder) = names.and_then(|names| names.folder.as_ref()) {
            let by_day = self.session.budget_for == BudgetFor::Day;
            let file = AppFile::Spent.beside(folder);
            self.session.spent = Spent::kept(file, Arc::new(SystemClock), by_day);
        }
        self
    }

    /// With how its models work together in the place of the files that say it: for a caller who
    /// changes something in that before the session starts.
    pub fn resolve(mut self) -> Result<Self, String> {
        self.names_known()?;
        self.session = resolved(self.session)?;
        Ok(self)
    }

    /// The files in use can be told from the models, and the classes they are of are there.
    fn names_known(&mut self) -> Result<(), String> {
        let Some(names) = &mut self.session.team else {
            return Ok(());
        };
        let models = self.models.iter().map(|model| model.name.clone());
        names.models = Some(models.collect());
        let ids = (self.models.iter()).map(|model| (model.name.clone(), model.model.clone()));
        names.ids = Some(ids.collect());
        python::needed(names)
    }

    /// What `Embedded::start` makes of this configuration, for `Embedded::with` to start, with
    /// the session's records kept in `records`; `records_dir` and what is said of the files in it
    /// are not read. A tool that reads the records while the session runs starts it this way.
    pub fn setup(
        self,
        secrets: Option<Arc<dyn SecretStore>>,
        records: Records,
    ) -> Result<(Setup, Settings), Wording> {
        self.parts(secrets, None, records)
    }

    /// [`AppConfig::setup`], with every model request and response kept in `archive`.
    ///
    /// Only the models the session uses are made: an agent's own, its backup's and its done
    /// check's, the judge, the pointing model and those who are asked the other short questions.
    /// The others may lack a key or a sign-in, since the file lists models for Settings and for
    /// `--run-task --model` to choose from, and a model that cannot be made stops the session.
    /// But for a Live model whose key is not there yet, which is made when it is first
    /// used (`Later`): the app's default configuration has one for Live mode, and a user who
    /// never turns Live on needs no key for it.
    pub fn parts(
        mut self,
        secrets: Option<Arc<dyn SecretStore>>,
        archive: Option<Archive>,
        records: Records,
    ) -> Result<(Setup, Settings), Wording> {
        self.names_known()?;
        let names = self.session.team.as_ref();
        let beside = names.and_then(|names| names.folder.clone());
        let session = resolved(self.session)?;
        // A model that is used in a way of its own somewhere is one more.
        let models = team::with_used(&self.models, &session)?;
        let mut models: Vec<ModelConfig> =
            models.into_iter().map(ModelConfig::with_profile).collect();
        // An agent names its model: of two with one name it would be told what the one can do and
        // be given the other.
        for (index, model) in models.iter().enumerate() {
            if models[..index].iter().any(|other| other.name == model.name) {
                return Err(say!("start.duplicate_model", name = &model.name));
            }
        }
        let providers = models.iter().map(|m| (m.name.as_str(), m.provider));
        for chosen in session.chosen.iter().flat_map(Chosen::all) {
            team::check(chosen, providers.clone())?;
        }
        let mut session = team::with_live(session, providers.clone())?;
        no_decision_model_writes(&session, providers.clone())?;
        if session.checks.is_some() || !session.chosen.is_empty() {
            fits::check(&session, providers)?;
        }
        if let Some(beside) = beside {
            let switched = self.catalogue.unwrap_or_default();
            voices::stand_in(&mut session, &mut models, &beside, &switched);
        }
        for agent in session
            .agents
            .iter_mut()
            .filter(|agent| agent.points.is_none())
        {
            // An agent whose model is not among them stays as it is: the core refuses it.
            let model = models.iter().find(|model| model.name == agent.model);
            agent.points = model.and_then(|model| model.points);
        }
        for agent in session
            .agents
            .iter_mut()
            .filter(|agent| agent.observation.is_none())
        {
            let model = models.iter().find(|model| model.name == agent.model);
            agent.observation = model.and_then(|model| model.observation);
        }
        // A backup model writes points its own way too.
        for hedge in session
            .agents
            .iter_mut()
            .filter_map(|agent| agent.hedge.as_mut())
            .filter(|hedge| hedge.points.is_none())
        {
            let model = models.iter().find(|model| model.name == hedge.model);
            hedge.points = model.and_then(|model| model.points);
        }
        // Those that point too, and each is asked and read its own way.
        let pointers = [&mut session.pointer, &mut session.every_click];
        for pointer in pointers.into_iter().flatten() {
            let Some(model) = models.iter().find(|model| model.name == pointer.model) else {
                continue;
            };
            if model.observation == Some(Observation::A11yTree) {
                return Err(say!("start.blind_pointer", name = &model.name));
            }
            pointer.points = pointer.points.or(model.points);
            pointer.ask = pointer.ask.take().or_else(|| model.ask.clone());
            pointer.answer = pointer.answer.take().or_else(|| model.answer.clone());
        }
        // So do those who are asked the other short questions.
        for name in session.questions().into_iter().flat_map(|asked| asked.ask) {
            let model = models.iter().find(|model| model.name == name);
            if model.is_some_and(|model| model.observation == Some(Observation::A11yTree)) {
                return Err(say!("start.blind_helper", name = name));
            }
        }
        // How likely a decision model says the same thing is, is its own too.
        let judge = models
            .iter()
            .find(|model| Some(&model.name) == session.judge.as_ref());
        if let Some(own) = judge.and_then(|model| model.thresholds) {
            session.judge_thresholds = own;
        }
        let used = used(&session);
        let configs: Vec<ModelConfig> = models
            .into_iter()
            .filter(|model| used.contains(&model.name))
            .collect();
        // One sign-in for all the ChatGPT models: they share its token and take turns to
        // refresh it. Without the shell's store, each says it has no sign-in.
        let signs_in = configs.iter().any(|m| m.provider == Provider::Chatgpt);
        let chatgpt = match secrets {
            Some(secrets) if signs_in => {
                Some(ChatGpt::new(secrets, None).map_err(|error| error.detail)?)
            }
            _ => None,
        };
        let mut models: HashMap<String, Arc<dyn Model>> = HashMap::new();
        for model in configs {
            let name = model.name.clone();
            let keyless = model.provider.is_live()
                && model
                    .api_key_env
                    .as_deref()
                    .is_some_and(|name| ra_model::keys::find(name).is_none());
            if keyless {
                let later = Later {
                    config: model,
                    archive: archive.clone(),
                    made: Mutex::new(None),
                };
                models.insert(name, Arc::new(later));
                continue;
            }
            let made = match (&chatgpt, model.provider) {
                (Some(chatgpt), Provider::Chatgpt) => {
                    RigModel::signed_in(model, archive.clone(), chatgpt.clone())
                }
                _ => RigModel::new(model, archive.clone()),
            };
            let model =
                made.map_err(|error| say!("start.model", name = &name, why = error.detail))?;
            models.insert(name, Arc::new(model));
        }
        // One app has one talk with the user, whichever session it is in.
        static TALK: LazyLock<ra_core::Talk> = LazyLock::new(ra_core::Talk::default);
        session.talk = TALK.clone();
        let setup = Setup {
            config: session,
            models,
            records,
            clock: Arc::new(SystemClock),
        };
        Ok((setup, self.gate.into()))
    }
}

/// The models a session makes requests to, by their names in the configuration.
pub fn used(session: &ra_core::Config) -> HashSet<String> {
    let checks = session.agents.iter().filter_map(|agent| {
        let check = agent.done_check.as_ref()?;
        check.model.clone()
    });
    writers(session)
        .chain(checks)
        .chain(session.asked())
        .collect()
}

/// The models a session asks for words, by name: all it uses but those of
/// [`ra_core::Config::asked`] and those that check whether a task is finished
/// ([`ra_core::DoneCheckConfig`]), which are asked a typed question.
fn writers(session: &ra_core::Config) -> impl Iterator<Item = String> {
    session
        .agents
        .iter()
        .flat_map(|agent| {
            [
                agent.model_name(),
                agent.hedge.as_ref().map(|hedge| hedge.model.as_str()),
            ]
        })
        .flatten()
        .chain(session.pointer.iter().map(|pointer| pointer.model.as_str()))
        .chain(session.policy.iter().flat_map(|policies| policies.models()))
        .chain(session.checks.iter().flat_map(|team| team.models()))
        .map(str::to_owned)
        .chain(session.written().flat_map(AnyMember::models))
}

/// The session with what its files say in their place. A shell that read the configuration itself
/// says where these are, and beside them is what goes with policies, and the user's memory.
fn resolved(session: ra_core::Config) -> Result<ra_core::Config, String> {
    let names = session.team.as_ref();
    let beside = names.and_then(|names| names.folder.clone());
    let mut session = session.resolve()?;
    if let Some((policy, beside)) = session.policy.as_mut().zip(beside.as_ref()) {
        files_beside(policy, beside);
    }
    if let Some(beside) = &beside {
        session.memory = memory::beside(session.memory, beside);
    }
    Ok(session)
}

/// Where the files are that go with policies: beside the configuration, and so beside `file`, unless
/// it says another place. It is an app's, whose user is asked about them unless it says otherwise.
fn files_beside(policy: &mut PolicyConfig, file: &Path) {
    let tools = || AppFile::Tools.beside(file);
    policy.folder.get_or_insert_with(tools);
    policy.ask_to_write.get_or_insert(true);
    policy.ask_to_keep.get_or_insert(true);
    if let Some(instructions) = policy.instructions.as_mut().filter(|it| it.is_relative()) {
        let beside = file.with_file_name("").join(&*instructions);
        // Said once: the next to ask finds it whole.
        *instructions = std::path::absolute(&beside).unwrap_or(beside);
    }
}

/// The browser's profile is where the app of the configuration beside `file` has it, unless it says
/// another place.
pub fn browser_beside(browser: &mut BrowserConfig, file: &Path) {
    let profile = || AppFile::Browser.beside(file);
    browser.profile.get_or_insert_with(profile);
}

/// Refuses a session that asks a decision model for words: it answers typed questions only.
fn no_decision_model_writes<'a>(
    session: &ra_core::Config,
    models: impl Iterator<Item = (&'a str, Provider)>,
) -> Result<(), Wording> {
    let decide: HashSet<&str> = models
        .filter(|(_, provider)| provider.decides())
        .map(|(name, _)| name)
        .collect();
    match writers(session).find(|name| decide.contains(name.as_str())) {
        Some(name) => Err(say!("start.decision_model", name = name)),
        None => Ok(()),
    }
}

/// A model that is made when it is first used, and until it could be made, at each use: Live
/// mode's, whose key the user may save after the session started. The app puts a key it is
/// given into this process's environment at once, so the next time Live is turned on finds it.
struct Later {
    config: ModelConfig,
    archive: Option<Archive>,
    made: Mutex<Option<Arc<RigModel>>>,
}

impl Later {
    fn model(&self) -> Result<Arc<RigModel>, ra_model::Error> {
        let mut made = self
            .made
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(model) = made.as_ref() {
            return Ok(model.clone());
        }
        let model = Arc::new(RigModel::new(self.config.clone(), self.archive.clone())?);
        *made = Some(model.clone());
        Ok(model)
    }
}

impl Model for Later {
    fn name(&self) -> &str {
        &self.config.name
    }

    fn id(&self) -> &str {
        &self.config.model
    }

    fn observation(&self) -> Option<Observation> {
        self.config.observation
    }

    fn points(&self) -> Option<PointsConfig> {
        self.config.points
    }

    fn effort(&self) -> Option<Effort> {
        self.config.effort
    }

    fn instruction(&self) -> Option<&str> {
        self.config.instruction.as_deref()
    }

    fn stream(&self, request: Request) -> Reply {
        match self.model() {
            Ok(model) => model.stream(request),
            Err(error) => Box::pin(futures_util::stream::once(async move { Err(error) })),
        }
    }

    fn live(&self, setup: LiveSetup) -> Result<LiveSession, ra_model::Error> {
        self.model()?.live(setup)
    }
}

/// What the user sets about the gate ([`ra_gate::Settings`]).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct GateConfig {
    pub user_quiet_ms: u32,
    pub frame_fresh_ms: u32,
    pub target_margin_px: f64,
    pub frame_history: usize,
    /// Nobody is asked before an action: every question counts as a yes given in advance
    /// ([`ra_gate::Settings::pre_authorized`]). For benchmark and test runs; Settings does not
    /// show it.
    pub pre_authorized: bool,
    /// Actions are done without the real pointer where the shell can, and the user moving the
    /// pointer does not take the task back ([`ra_gate::Settings::act_in_background`]). On unless
    /// the user turns it off.
    pub act_in_background: bool,
    /// A click that needs the real pointer takes it for the length of the click and puts it
    /// back, so the user moving the pointer does not hold it up
    /// ([`ra_gate::Settings::borrow_pointer`]). Off unless the user turns it on.
    pub borrow_pointer: bool,
    /// How many tries in a row at one target may show no effect before the next is refused, and
    /// how far apart, in pixels of the frame, two points are still one target
    /// ([`ra_gate::Settings::tries`]).
    pub tries: u32,
    pub same_target_px: f64,
    /// How often the user is asked about one action that they leave unanswered before it is refused
    /// until they say or do something ([`ra_gate::Settings::questions`]).
    pub questions: u32,
    /// For how long the question before a message says that the same text went out there
    /// ([`ra_gate::Settings::same_text_ms`]).
    pub same_text_ms: u32,
}

impl Default for GateConfig {
    fn default() -> Self {
        let Settings {
            user_quiet_ms,
            frame_fresh_ms,
            target_margin_px,
            frame_history,
            pre_authorized,
            act_in_background,
            borrow_pointer,
            // The gate's own: no configuration sets how long a policy may keep a key down.
            policy_hold_ms: _,
            tries,
            same_target_px,
            questions,
            same_text_ms,
        } = Settings::default();
        Self {
            user_quiet_ms,
            frame_fresh_ms,
            target_margin_px,
            frame_history,
            pre_authorized,
            act_in_background,
            borrow_pointer,
            tries,
            same_target_px,
            questions,
            same_text_ms,
        }
    }
}

impl From<GateConfig> for Settings {
    fn from(config: GateConfig) -> Self {
        Self {
            user_quiet_ms: config.user_quiet_ms,
            frame_fresh_ms: config.frame_fresh_ms,
            target_margin_px: config.target_margin_px,
            frame_history: config.frame_history,
            pre_authorized: config.pre_authorized,
            act_in_background: config.act_in_background,
            borrow_pointer: config.borrow_pointer,
            tries: config.tries,
            same_target_px: config.same_target_px,
            questions: config.questions,
            same_text_ms: config.same_text_ms,
            ..Self::default()
        }
    }
}
