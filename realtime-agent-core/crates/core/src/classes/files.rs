//! The files that pick a class and fill in its values: `teams/NAME.json`, beside the
//! configuration, which names the one in use. The app comes with one for each usual way
//! (`shipped/`); a file of the user's with the same name takes its place, and holds what no shipped
//! file can: the names of their models. It can hold all that is this team's own
//! ([`super::blocks`]), Live among it.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ra_model::Model;
use ra_words::{Wording, say};
use serde::de::value::MapAccessDeserializer;
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Value, json};

use super::blocks::{Block, Fields, LiveBlock};
use super::code::only;
use super::text::Object;
use super::{Class, Lowered, Mode, Takes, There, Values, WhyNot};
use crate::checks::Delegate;
use crate::member::Team;
use crate::member::ours::Route;
use crate::records::SAYS_WHOSE;
use crate::{AgentConfig, Config, LiveConfig};

/// `session.team`: the team in use, `"careful"`, or with what else is said of it
/// `{"name": "careful", "folder": "..."}`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields, remote = "Self")]
pub struct InUse {
    /// Its file's. Left out: there is only Live.
    pub name: Option<String>,
    /// For one run: the main model in place of its file's. Every task stays with it: none goes
    /// to another agent at its start.
    pub model: Option<String>,
    /// Where the user's files are. Whoever reads the configuration file fills in
    /// `AppFile::Teams` beside it; without one there are only the files the app comes with.
    pub folder: Option<PathBuf>,
    pub python: PythonConfig,
    /// The names of the configuration's models, which whoever reads it fills in: a file may name
    /// another in the place of a model ([`There`]).
    #[serde(skip)]
    pub models: Option<Vec<String>>,
    /// The same names, each with its provider's id of the model, for a file that came from another
    /// computer ([`File::models`]).
    #[serde(skip)]
    pub ids: Option<Vec<(String, String)>>,
}

impl<'de> Deserialize<'de> for InUse {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Either;
        impl<'de> Visitor<'de> for Either {
            type Value = InUse;

            fn expecting(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
                to.write_str("the name of a team, or an object that has it")
            }

            fn visit_str<E>(self, name: &str) -> Result<InUse, E> {
                Ok(name.into())
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<InUse, A::Error> {
                InUse::deserialize(MapAccessDeserializer::new(map))
            }
        }
        from.deserialize_any(Either)
    }
}

impl From<&str> for InUse {
    fn from(name: &str) -> Self {
        Self {
            name: Some(name.into()),
            ..Self::default()
        }
    }
}

/// How classes that the user wrote in Python run (docs/extend/python.md). Their files are in the folder
/// too.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PythonConfig {
    /// The interpreter: `python3`, the path of another, or a command line that ends in one.
    pub command: String,
    /// How long it and the file may take to be there, with what the file imports.
    pub starts_within_s: f64,
    /// How long the file's code may do nothing but compute before it counts as hung.
    pub answers_within_s: f64,
    /// The files the user said yes to, each with the SHA-256 of what was in it then. No other
    /// runs, nor one of these that changed.
    pub allowed: BTreeMap<String, String>,
}

impl Default for PythonConfig {
    fn default() -> Self {
        Self {
            // Python's installer for Windows has no `python3`.
            command: if cfg!(windows) { "python" } else { "python3" }.into(),
            starts_within_s: 30.0,
            answers_within_s: 10.0,
            allowed: BTreeMap::new(),
        }
    }
}

impl InUse {
    pub fn there(&self) -> There<'_> {
        There {
            folder: self.folder.as_deref(),
            models: self.models.as_deref(),
            ids: self.ids.as_deref(),
        }
    }
}

/// What a file holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    pub class: String,
    pub version: u32,
    /// What Settings calls it, and what it says of it, in one language or in several. Left out: the
    /// file's name, and what its class does.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "words"
    )]
    pub title: Option<Wording>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "words"
    )]
    pub info: Option<Wording>,
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
    /// Fields of the session's `hand`, `policy` and `limits` that are otherwise with this team.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hand: Option<Fields>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy: Option<Fields>,
    /// Field by field in the place of the session's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<LiveBlock>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<Fields>,
    /// The names of the command-line agents it may hand work to. Left out: all there are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cli_agents: Option<Vec<String>>,
    /// The models named above, each with its provider's id: in a file for another computer, where
    /// they may have other names.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub models: BTreeMap<String, String>,
}

fn words<S: Serializer>(words: &Option<Wording>, to: S) -> Result<S::Ok, S::Error> {
    words.as_ref().map(Wording::written).serialize(to)
}

/// A file the app comes with.
pub struct Shipped {
    pub name: &'static str,
    text: &'static str,
}

const fn shipped(name: &'static str, text: &'static str) -> Shipped {
    Shipped { name, text }
}

/// In the order Settings offers them.
pub static SHIPPED: [Shipped; 4] = [
    shipped("one", include_str!("shipped/one.json")),
    shipped("watch", include_str!("shipped/watch.json")),
    shipped("switch", include_str!("shipped/switch.json")),
    shipped("route", include_str!("shipped/route.json")),
];

impl Shipped {
    pub fn file(&self) -> File {
        serde_json::from_str(self.text).expect("a shipped file reads")
    }

    pub fn find(name: &str) -> Option<&'static Self> {
        SHIPPED.iter().find(|s| s.name == name)
    }
}

/// A file in use, with its values as the session has them.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Chosen {
    #[serde(skip)]
    pub mode: Mode,
    pub name: String,
    /// What the file calls it.
    #[serde(skip)]
    pub title: Option<Wording>,
    /// Where the user's file is; none for one of the app's.
    pub file: Option<PathBuf>,
    pub class: String,
    pub version: u32,
    /// With the defaults filled in.
    pub params: Values,
    /// What the class declared when it was read.
    #[serde(skip)]
    pub declared: Arc<Class>,
    /// The switches it was made for; for Live's, those of the file for ordinary tasks that go with
    /// it.
    #[serde(skip)]
    pub takes: Takes,
    /// The files among its values, by the names of the members they stand for.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub teams: BTreeMap<String, Chosen>,
}

impl File {
    /// One with nothing of its own beside its values.
    pub fn new(class: &str, version: u32, params: BTreeMap<String, Value>) -> Self {
        Self {
            class: class.into(),
            version,
            title: None,
            info: None,
            params,
            hand: None,
            policy: None,
            live: None,
            limits: None,
            cli_agents: None,
            models: BTreeMap::new(),
        }
    }

    /// Its text, which is what is on disk.
    pub fn text(&self) -> String {
        let text = serde_json::to_string_pretty(self).expect("names and values");
        text + "\n"
    }

    /// Without the values that are the default anyway: a file says what is its own.
    pub fn without_defaults(mut self, class: &Class) -> Self {
        self.params = class.own(self.params);
        self
    }

    /// The error names the place in the file and, for a field that is not known, those that are.
    pub fn read(text: &str) -> Result<Self, String> {
        let mut json = serde_json::Deserializer::from_str(text);
        let file = serde_path_to_error::deserialize(&mut json).map_err(|e| {
            match e.path().to_string().as_str() {
                "." => e.inner().to_string(),
                place => format!("{place}: {}", e.inner()),
            }
        })?;
        json.end().map_err(|e| e.to_string())?;
        Ok(file)
    }

    /// The names of the parts its values pick.
    pub fn parts(&self) -> Vec<String> {
        (self.known()).map_or(Vec::new(), |class| class.parts(&self.params))
    }

    /// Its class, when this program has it in this version and for `mode`.
    pub fn class(&self, mode: Mode) -> Result<Arc<Class>, String> {
        let class = self.known()?;
        if !class.modes.contains(&mode) {
            let what = match mode {
                Mode::Normal => "ordinary tasks",
                Mode::Live => "Live",
            };
            return Err(format!("{} is not for {what}", self.class));
        }
        Ok(class)
    }

    /// Its class, when this program has it in this version.
    pub fn known(&self) -> Result<Arc<Class>, String> {
        let classes = super::all();
        let Some(class) = classes.iter().find(|c| c.id == self.class) else {
            let ids: Vec<_> = classes.iter().map(|c| c.id.as_str()).collect();
            return Err(format!(
                "there is no class of team called {}; there are {}",
                self.class,
                ids.join(", ")
            ));
        };
        if class.version != self.version {
            return Err(format!(
                "it is for version {} of {}, and this program has version {}",
                self.version, self.class, class.version
            ));
        }
        Ok(class.clone())
    }
}

/// Whether `name` can be a file's.
pub fn check_name(name: &str) -> Result<(), String> {
    let fits = !name.is_empty()
        && name.trim() == name
        && !name.starts_with('.')
        && name.chars().count() <= 80
        && !name.contains(|c: char| c.is_control() || "/\\:*?\"<>|".contains(c));
    if fits {
        Ok(())
    } else {
        Err(format!(
            "{name:?} cannot be a name: use up to 80 letters, digits, spaces and dashes"
        ))
    }
}

pub fn path(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("{name}.json"))
}

/// The file called `name`, and where it is when it is the user's. A class that the app has no file
/// for is there by its id, with nothing filled in, until the user has a file of that name.
pub fn find(folder: Option<&Path>, name: &str) -> Result<(File, Option<PathBuf>), String> {
    check_name(name)?;
    if let Some(path) = folder.map(|folder| path(folder, name)) {
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                let file = File::read(&text).map_err(|e| format!("{}: {e}", path.display()))?;
                return Ok((file, Some(path)));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
    if let Some(shipped) = Shipped::find(name) {
        return Ok((shipped.file(), None));
    }
    if let Some(class) = super::all().iter().find(|class| class.id == name) {
        return Ok((File::new(&class.id, class.version, BTreeMap::new()), None));
    }
    let there: Vec<_> = SHIPPED.iter().map(|s| s.name).collect();
    Err(match folder {
        Some(folder) => format!(
            "{}: there is no such file, and the app has none called {name}; it has {}",
            path(folder, name).display(),
            there.join(", ")
        ),
        None => format!("the app has no team {name}; it has {}", there.join(", ")),
    })
}

/// Writes a file of the user's, whole or not at all, with the rights of the one it replaces; a new one is
/// theirs alone to read, and so is what is written until it is whole, in a file of its own beside it.
pub fn write(path: &Path, text: &str) -> Result<(), String> {
    // Where the text is, when the path is a link to it.
    let path = &path.canonicalize().unwrap_or_else(|_| path.into());
    let written = || {
        let mut name = path.file_name().unwrap_or_default().to_owned();
        name.push(".");
        let mut new = tempfile::Builder::new();
        let new = new.prefix(&name).suffix(".new");
        let folder = path.parent().unwrap_or(Path::new(""));
        std::fs::create_dir_all(folder)?;
        let mut new = new.tempfile_in(folder)?;
        new.write_all(text.as_bytes())?;
        if let Ok(old) = std::fs::metadata(path) {
            new.as_file().set_permissions(old.permissions())?;
        }
        new.persist(path).map(drop).map_err(|e| e.error)
    };
    written().map_err(|e: std::io::Error| format!("{}: {e}", path.display()))
}

/// Writes `file` into the folder of the user's files, as `name`.
pub fn save(folder: &Path, name: &str, file: &File) -> Result<(), String> {
    check_name(name)?;
    write(&path(folder, name), &file.text())
}

/// `name`, then `name-2` and so on.
pub fn numbered(name: &str) -> impl Iterator<Item = String> {
    let name = name.to_owned();
    (1..).map(move |n| match n {
        1 => name.clone(),
        n => format!("{name}-{n}"),
    })
}

/// `text` as a name a file can have.
pub(crate) fn name_from(text: &str) -> String {
    let name: String = text
        .chars()
        .map(|c| match check_name(&format!("a{c}a")) {
            Ok(()) => c,
            Err(_) => '-',
        })
        .take(70)
        .collect();
    let name = name.trim().trim_start_matches('.');
    if name.is_empty() { "imported" } else { name }.into()
}

/// Adds a file somebody made to the user's: under the name it has, or with a number after it
/// when another has that name. Gives the name.
pub fn add(folder: &Path, wanted: &str, file: &File) -> Result<String, String> {
    // As they are written: two are equal ([`Wording`]) whose words differ in another language only.
    let written = |file: &File| json!(file);
    let name = numbered(&name_from(wanted))
        .find(|name| match find(Some(folder), name) {
            Ok((there, path)) => path.is_some() && written(&there) == written(file),
            Err(_) => !path(folder, name).exists(),
        })
        .expect("there is always a next number");
    // One that is there already stays as the user has it.
    if !path(folder, &name).exists() {
        save(folder, &name, file)?;
    }
    Ok(name)
}

/// Writes a configuration that was read as `before`, unless somebody changed it since.
pub fn replace(path: &Path, before: &str, after: &str) -> Result<(), String> {
    let now = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if now != before {
        return Err(format!(
            "{} changed while this change was being saved, so it was left as it is now. Make the \
             change again",
            path.display()
        ));
    }
    write(path, after)
}

/// Has the configuration at `path` name the team `name`.
pub fn choose(path: &Path, name: &str) -> Result<(), String> {
    in_session(path, |session| {
        let name = json!(name).to_string();
        let team = session.get("team").filter(|team| team.starts_with('{'));
        let team = match team {
            Some(team) => Object::read(team)?.with("name", Some(&name)),
            None => name,
        };
        Ok(session.with("team", Some(&team)))
    })
}

/// Has the configuration at `path` say this of Live for every team that does not say otherwise.
pub fn say_live(path: &Path, live: &LiveBlock) -> Result<(), String> {
    in_session(path, |session| {
        Ok(session.with("live", Some(&json!(live).to_string())))
    })
}

/// Changes the session's part of the configuration at `path`, and nothing else of its text.
fn in_session(
    path: &Path,
    change: impl Fn(&Object) -> Result<String, String>,
) -> Result<(), String> {
    let wrong = |e: String| format!("{}: {e}", path.display());
    let text = std::fs::read_to_string(path).map_err(|e| wrong(e.to_string()))?;
    let changed = || {
        let whole = Object::read(&text)?;
        let session = whole.get("session").ok_or("there is no session in it")?;
        let new = change(&Object::read(session)?)?;
        Ok(whole.with("session", Some(&new)))
    };
    replace(path, &text, &changed().map_err(wrong)?)
}

/// Adds the text of a Python file under the name `wanted`, or that and a number when another text
/// has it. Returns the file's name.
pub fn add_python(folder: &Path, wanted: &str, text: &str) -> Result<String, String> {
    let stem = wanted.strip_suffix(PYTHON).unwrap_or(wanted);
    let file = numbered(&name_from(stem))
        .map(|name| name + PYTHON)
        .find(|file| {
            let there = std::fs::read(folder.join(file));
            there.map_or_else(
                |_| !folder.join(file).exists(),
                |there| there == text.as_bytes(),
            )
        })
        .expect("there is always a next number");
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    write(&folder.join(&file), text)?;
    Ok(file)
}

/// Has the configuration at `path` say that the user said yes to the Python file `file` with the
/// text of this SHA-256, or, without one, that they take it back.
pub fn allow(path: &Path, file: &str, hash: Option<&str>) -> Result<(), String> {
    in_session(path, |session| {
        let team = match session.get("team") {
            None => "{}".into(),
            Some(team) if team.starts_with('{') => team.to_owned(),
            Some(name) => format!("{{\"name\": {name}}}"),
        };
        let team = Object::read(&team)?;
        let python = Object::read(team.get("python").unwrap_or("{}"))?;
        let allowed = Object::read(python.get("allowed").unwrap_or("{}"))?;
        let hash = hash.map(|hash| json!(hash).to_string());
        let allowed = allowed.with(file, hash.as_deref());
        let python = python.with("allowed", Some(&allowed));
        let team = team.with("python", Some(&python));
        Ok(session.with("team", Some(&team)))
    })
}

/// How the name of a Python file ends.
pub const PYTHON: &str = ".py";

/// The names of the user's files, in order.
pub fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            name.strip_suffix(".json").map(str::to_owned)
        })
        .filter(|name| check_name(name).is_ok())
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

/// A file that is to be used, or tried.
#[derive(Debug, Clone, PartialEq)]
pub struct Picked {
    pub mode: Mode,
    pub name: String,
    pub file: File,
    /// Where it is, when it is the user's.
    pub path: Option<PathBuf>,
}

impl Picked {
    /// The file as it is on this computer ([`File::at_home`]).
    pub fn find(there: &There, name: &str) -> Result<Self, String> {
        let (file, path) = find(there.folder, name)?;
        Ok(Self {
            mode: Mode::Normal,
            name: name.into(),
            file: file.at_home(there),
            path,
        })
    }

    /// What the session says of Live, for a team that does not say it itself.
    pub fn of_session(live: LiveBlock) -> Self {
        Self {
            mode: Mode::Live,
            name: live.class.clone(),
            file: live.into(),
            path: None,
        }
    }

    pub(super) fn wrong(&self, why: String) -> String {
        // A team of the app's has no Live of its own.
        match (self.mode, &self.path) {
            (Mode::Live, None) => format!("session.live: {why}"),
            (_, path) => format!("{}: {why}", place(&self.name, path.as_deref())),
        }
    }

    fn class(&self) -> Result<Arc<Class>, String> {
        self.file.class(self.mode).map_err(|e| self.wrong(e))
    }

    /// Adds what the class makes of the file's values to the session. Returns the names of its own
    /// agents too. `above`: the files it does a part in, the outermost first.
    pub(super) fn lower(
        &self,
        there: &There,
        above: &mut Vec<String>,
        into: &mut Lowered,
    ) -> Result<(Vec<String>, Chosen), String> {
        if let Some(at) = above.iter().position(|one| *one == self.name) {
            let round: Vec<_> = above[at..].iter().map(String::as_str).collect();
            return Err(format!(
                "{} would do a part in itself: {} -> {}",
                self.name,
                round.join(" -> "),
                self.name
            ));
        }
        let class = self.class()?;
        let params =
            class
                .values(&self.file.params)
                .map_err(|e| match (&self.path, there.folder) {
                    (None, Some(folder)) => self.wrong(format!(
                        "{e}. Set it in Settings, or in a file of your own: {}",
                        path(folder, &self.name).display()
                    )),
                    _ => self.wrong(e),
                })?;
        above.push(self.name.clone());
        let lowered = class.lowers(&params, there, above, into);
        let (own, teams) = lowered.map_err(|e| self.wrong(e))?;
        above.pop();
        let chosen = Chosen {
            mode: self.mode,
            name: self.name.clone(),
            title: self.file.title.clone(),
            file: self.path.clone(),
            class: self.file.class.clone(),
            version: self.file.version,
            params,
            declared: class,
            takes: into.takes,
            teams,
        };
        Ok((own, chosen))
    }
}

/// What Settings calls the choice `name`, whose file is `file`, and what it says of it.
pub fn titled(name: &str, file: &File, class: &Class) -> (Wording, Wording) {
    // The app's own, or one it has no file for.
    let shipped = Shipped::find(name).is_some_and(|s| s.file().class == class.id);
    let usual = match shipped || name == class.id {
        true => (class.title.clone(), class.info.clone()),
        // The user's own: the name they gave it, and what it does.
        false => (name.into(), class.info.clone()),
    };
    (
        file.title.clone().unwrap_or(usual.0),
        file.info.clone().unwrap_or(usual.1),
    )
}

impl Chosen {
    /// What Settings calls it.
    pub fn called(&self) -> Wording {
        let file = File {
            title: self.title.clone(),
            ..File::new(&self.class, self.version, BTreeMap::new())
        };
        titled(&self.name, &file, &self.declared).0
    }

    /// The file, for whoever reads what is wrong with it.
    pub fn place(&self) -> String {
        place(&self.name, self.file.as_deref())
    }
}

fn place(name: &str, path: Option<&Path>) -> String {
    path.map_or_else(
        || format!("the app's team {name}"),
        |path| path.display().to_string(),
    )
}

/// The first record of a run: the team it was made with and all its values, Live's among them, the
/// helpers of `hand`, the agents that makes, every model by its provider's name for it, all other
/// settings and the program's commit. Among the settings are no key, no file or folder of the
/// user's and none of their words. A file changed later, or a default that moved, so does not hide
/// what a run was made with.
pub(crate) fn run(config: &Config, models: &HashMap<String, Arc<dyn Model>>) -> Value {
    let used = |mode| config.chosen.iter().find(|c| c.mode == mode);
    let mut team = json!(used(Mode::Normal));
    if let Some(live) = used(Mode::Live) {
        team["live"] = json!({
            "class": live.class, "version": live.version, "params": live.params,
        });
    }
    let members: Vec<_> = config
        .agents
        .iter()
        .map(|agent| {
            let mut member = json!({
                "name": agent.name, "model": agent.model_name(), "may_act": agent.may_act,
                "live": agent.live.is_some(),
            });
            if let Some(title) = &agent.title {
                member["title"] = json!(title);
            }
            member
        })
        .collect();
    let models: BTreeMap<_, _> = (models.iter())
        .map(|(name, model)| {
            let about = json!({
                "id": model.id(), "effort": model.effort(), "observation": model.observation(),
            });
            (name, about)
        })
        .collect();
    let cli_agents = config.cli_agents.agents.iter().map(|agent| &agent.name);
    let mut run = json!({
        "kind": "run",
        "core_ms": 0.0,
        SAYS_WHOSE: true,
        "program": Some(env!("RA_COMMIT")).filter(|commit| !commit.is_empty()),
        "team": team,
        "hand": config.held.clone().unwrap_or_default().record(),
        "policy": config.policy,
        "limits": config.limits,
        "cli_agents": cli_agents.collect::<Vec<_>>(),
        "members": members,
        "models": models,
        "settings": config,
    });
    if !config.python.is_empty() {
        run["python"] = json!(config.python);
    }
    run
}

impl Config {
    /// The session as it starts: what the files and `hand` say put in their place, and checked.
    /// One that is resolved stays as it is.
    pub fn resolve(mut self) -> Result<Self, String> {
        if self.team.is_some() || self.live.is_some() {
            let team = self.team.take().unwrap_or_default();
            self = self.lower(&team)?;
        }
        self = self.helped()?;
        self.policy = self.policy.filter(|policy| policy.on);
        if let Some(plan) = &self.checks {
            plan.validate(&self.agents)?;
            if let Some(delegate) = plan.live {
                for live in self.agents.iter_mut().filter_map(|a| a.live.as_mut()) {
                    live.alone = delegate == Delegate::None;
                }
            }
            crate::session::validate_team(&self)?;
        }
        self.cli_agents.check()?;
        self.browser.check(&self.cli_agents.agents)?;
        Ok(self)
    }

    /// Puts what the team in use comes to in the place of its name.
    fn lower(self, in_use: &InUse) -> Result<Self, String> {
        let there = in_use.there();
        let name = in_use.name.as_deref();
        let mut team = name.map(|name| Picked::find(&there, name)).transpose()?;
        if let Some(model) = &in_use.model {
            let class = team.as_ref().map(|team| team.class()).transpose()?;
            let main = class.as_ref().and_then(|class| class.main(Mode::Normal));
            let (Some(team), Some(main)) = (&mut team, main) else {
                return Err(format!("there is no team to run {model} in"));
            };
            let params = &mut team.file.params;
            params.insert(main.name.clone(), model.as_str().into());
        }
        let mut config = self.arranged(team, &there)?;
        let route = |way: &Team| way.members[&way.outermost].get::<Route>().cloned();
        if in_use.model.is_some()
            && let Some(route) = config.members.as_ref().and_then(route)
        {
            // The task is for that model, however hard it is.
            let teams = !config.inner.is_empty() || !config.code.is_empty();
            config.members = teams.then(|| Team::new("route", only(&route.fast)));
        }
        Ok(config)
    }

    /// With a Live agent where a team leaves it open which kind of model does a part
    /// ([`super::Kind::AnyModel`]) and a Live one was chosen for it, which `is_live` tells: no
    /// file says it of a model. A session has one Live agent, so the one the user talks with in
    /// Live does that part itself. For a session that is resolved.
    pub fn with_live(mut self, is_live: impl Fn(&str) -> bool) -> Result<Self, String> {
        let open = self.open.clone();
        let chosen = |agent: &AgentConfig| open.contains(&agent.name) && is_live(&agent.model);
        let mut live = self.agents.iter().filter(|agent| chosen(agent));
        let Some(one) = live.next() else {
            return Ok(self);
        };
        if let Some(other) = live.next() {
            return Err(format!(
                "{} is to do the part of `{}` and {} that of `{}`, and only one Live model is at \
                 work at a time. Choose an ordinary model for one of them",
                one.model, one.name, other.model, other.name
            ));
        }
        let front = self.agents.iter().position(|agent| agent.live.is_some());
        let front = front.map(|front| self.agents.remove(front));
        for agent in self.agents.iter_mut().filter(|agent| chosen(agent)) {
            let model = &agent.model;
            if agent.hedge.is_some() {
                return Err(format!(
                    "{model} is a Live model, which has no backup model. Leave that one out"
                ));
            }
            let Some(front) = &front else {
                agent.live = Some(LiveConfig::default());
                continue;
            };
            if front.model != *model {
                return Err(format!(
                    "{model} is to do the tasks and {} to talk with you in Live, and only one Live \
                     model is at work at a time. Choose the same one for both, or an ordinary model \
                     for the tasks",
                    front.model
                ));
            }
            if !front.may_act {
                return Err(format!(
                    "{model} is to do the tasks, and in Live it may not use the mouse and \
                     keyboard. Let it use them there too, or choose another model for the tasks"
                ));
            }
            agent.live = front.live;
            let tools = self.checks.as_mut().map(|plan| &mut plan.tools);
            if let Some(tools) = tools
                && let Some(own) = tools.remove(&front.name)
            {
                tools.entry(agent.name.clone()).or_default().extend(own);
            }
        }
        crate::session::validate_team(&self)?;
        Ok(self)
    }

    /// Why Live or Persistent cannot be turned on as the two stand, for the user: the files in use
    /// say which of them their teams were made for. Agents that are written out take
    /// both.
    pub fn why_not(&self, live_on: bool, persistent_on: bool) -> WhyNot {
        // Those for ordinary tasks come first, and what they say holds for Live's too.
        let some = (self.chosen.iter()).filter(|chosen| chosen.takes != Takes::ALL);
        let says = some.map(|chosen| {
            // Live is a part of the team, by whose name the user knows it.
            let title = self.chosen[0].called();
            chosen.takes.why_not(&title, live_on, persistent_on)
        });
        says.reduce(WhyNot::or).unwrap_or_default()
    }

    /// The session with its models at work as these files say, and the helpers of `hand` with
    /// them.
    pub fn arranged(mut self, team: Option<Picked>, there: &There) -> Result<Self, String> {
        let mut live = self.live.take().map(Picked::of_session);
        if !self.agents.is_empty() {
            return match (&team, &live) {
                (None, None) => Ok(self),
                _ => Err(say!("start.written_agents").shown()),
            };
        }
        if let Some(team) = &team {
            self = team.file.put_over(self).map_err(|e| team.wrong(e))?;
            live = team.live(live);
        }
        let mut hand = self.hand.take();
        let mut lowered = Lowered::default();
        // Live alone has the helpers too: what it does is checked.
        if let (None, Some(hand)) = (&team, &hand) {
            hand.lower(&mut lowered);
        }
        for picked in [team, live].into_iter().flatten() {
            let (_, chosen) = picked.lower(there, &mut Vec::new(), &mut lowered)?;
            self.chosen.push(chosen);
            if picked.mode == Mode::Normal {
                hand = hand.filter(|_| lowered.has(Block::Hand));
                if let Some(hand) = &hand {
                    hand.lower(&mut lowered);
                }
            }
        }
        if let Some(hand) = hand {
            self.hold(hand)?;
        }
        self.policy = self.policy.filter(|_| lowered.has(Block::Policy));
        if !lowered.has(Block::CliAgents) {
            self.cli_agents.agents.clear();
        }
        Ok(self.made(lowered))
    }
}
