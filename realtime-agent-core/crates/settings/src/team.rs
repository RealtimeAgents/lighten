//! What Settings asks and changes of how the models work together: the files that pick a class
//! and fill in its values (`ra_core::classes`), and the name of the one in use in the configuration.
//! The files are read and written here, so that no shell has a copy of what they may hold. What a
//! team is drawn as is in `entry.rs`, who can stand in it in `offers.rs`, and how its file changes in
//! `change.rs`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use ra_core::classes::blocks::LiveBlock;
use ra_core::classes::files::{self, Picked, SHIPPED, Shipped};
use ra_core::classes::{Chosen, Class, File, InUse, Kind, Mode, Parameter, Part, There, parts};
use ra_core::member::AnyMember;
use ra_core::{Config, Sums};
use ra_model::used::{self, Used};
use ra_model::{ModelConfig, Provider, called};
use ra_protocol::app_files::AppFile;
use ra_words::{Wording, say};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::catalogue::{Catalogue, Switched};
use crate::offers::Told;
use crate::python::{self, Files};
use crate::voices;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    /// The configuration file.
    pub config: PathBuf,
    method: String,
    pub params: Value,
}

/// The value of a class for Live that says whether it is heard.
const SPEAK: &str = "speak";

/// The answer to one question in JSON (`ra_team_settings` of `ra_embed.h`).
pub fn settings(data: &[u8]) -> Result<Value, String> {
    /// Asked of no file.
    #[derive(Deserialize)]
    #[serde(tag = "method", content = "params", deny_unknown_fields)]
    enum Alone {
        #[serde(rename = "models.known")]
        Known { models: Vec<ModelConfig> },
        /// The variables that the accounts' keys are kept under.
        #[serde(rename = "models.keys")]
        Keys {},
        #[serde(rename = "history.delete")]
        Forget { log: PathBuf, task: u64 },
        #[serde(rename = "history.clear")]
        ForgetAll { folder: PathBuf },
        #[serde(rename = "history.export")]
        Table { folder: PathBuf, text: String },
        #[serde(rename = "history.text")]
        Text {
            log: PathBuf,
            task: u64,
            #[serde(default)]
            hide: String,
        },
        #[serde(rename = "history.give")]
        Give {
            log: PathBuf,
            task: u64,
            #[serde(default)]
            hide: String,
        },
    }
    match serde_json::from_slice(data) {
        Ok(Alone::Keys {}) => return Ok(json!({"keys": crate::account_keys()})),
        Ok(Alone::Known { models }) => {
            let known = models.iter();
            let told = Told::of(&models);
            let known = known.map(|model| (&model.name, told.known(model)));
            return Ok(json!({"known": known.collect::<HashMap<_, _>>()}));
        }
        Ok(Alone::Forget { log, task }) => {
            let gone = ra_core::forget_task(&log, task);
            return gone.map(|()| json!({})).map_err(|e| match e.kind() {
                std::io::ErrorKind::ResourceBusy => say!("page.task_runs").shown(),
                _ => e.to_string(),
            });
        }
        Ok(Alone::ForgetAll { folder }) => {
            let gone = ra_core::forget_tasks(&folder);
            return gone.map(|()| json!({})).map_err(|e| e.to_string());
        }
        Ok(Alone::Table { folder, text }) => {
            let file = ra_core::write_table(&folder, &text).map_err(|e| e.to_string())?;
            return Ok(json!({"file": file}));
        }
        Ok(Alone::Text { log, task, hide }) => {
            let text = ra_core::task_records(&log, task, &hide).map_err(|e| e.to_string())?;
            return Ok(json!({"text": text}));
        }
        Ok(Alone::Give { log, task, hide }) => {
            let file = ra_core::give_task(&log, task, &hide).map_err(|e| e.to_string())?;
            return Ok(json!({"file": file}));
        }
        Err(_) => {}
    }
    let request: Request = serde_json::from_slice(data).map_err(|e| e.to_string())?;
    request.answer()
}

pub(crate) fn read<T: DeserializeOwned>(value: &Value) -> Result<T, String> {
    serde_json::from_value(value.clone()).map_err(|e| e.to_string())
}

/// The configuration as far as it is read here.
pub(crate) struct Sheet {
    /// Those of the configuration, and after them those that the catalogue has on, as they would be in it.
    pub models: Vec<ModelConfig>,
    pub told: Told,
    /// The entries of the latter.
    new: Vec<Value>,
    pub catalogue: Catalogue,
    in_use: InUse,
    /// Whether the session has a team: without, its agents are written out, and who they are stays.
    arranged: bool,
    /// The session but for its team, as it is written.
    written: Value,
    /// The same as it was read; one that does not read has nothing.
    pub session: Config,
    /// Whether what Live says is heard, where no file says it.
    speaks: Option<bool>,
    /// Where the user's files are.
    pub folder: PathBuf,
}

impl Sheet {
    pub fn read(path: &Path) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct Whole {
            #[serde(default)]
            models: Vec<ModelConfig>,
            #[serde(default)]
            session: Value,
            #[serde(default)]
            voice: Value,
            #[serde(default)]
            catalogue: Option<Switched>,
        }
        let wrong = |e: String| format!("{}: {e}", path.display());
        let text = std::fs::read_to_string(path).map_err(|e| wrong(e.to_string()))?;
        let whole: Whole = serde_json::from_str(&text).map_err(|e| wrong(e.to_string()))?;
        let mut session = whole.session;
        let whole_session = session.clone();
        let team = session
            .as_object_mut()
            .and_then(|session| session.remove("team"));
        let arranged = team.is_some() || !session["live"].is_null();
        let mut in_use: InUse = team.map_or(Ok(InUse::default()), |team| {
            let why = |e| crate::unread(&whole_session, format!("session.team: {e}"));
            read(&team).map_err(|e| wrong(why(e).shown()))
        })?;
        let switched = whole.catalogue.unwrap_or_default();
        let catalogue = Catalogue::read(path, &whole.models, &switched);
        let new = catalogue.entries(&whole.models);
        let mut models = whole.models;
        models.extend(
            new.iter()
                .map(|new| read(new).expect("an entry of our own")),
        );
        in_use.models = Some(models.iter().map(|m| m.name.clone()).collect());
        let ids = models.iter().map(|m| (m.name.clone(), m.model.clone()));
        in_use.ids = Some(ids.collect());
        Ok(Self {
            told: Told::of(&models),
            models,
            new,
            catalogue,
            folder: in_use
                .folder
                .clone()
                .unwrap_or_else(|| AppFile::Teams.beside(path)),
            in_use,
            arranged,
            session: read(&session)
                .or_else(|_| read(&json!({})))
                .expect("all of a session has a default"),
            written: session,
            speaks: whole.voice["live"]["speak"].as_bool(),
        })
    }

    pub fn providers(&self) -> impl Iterator<Item = (&str, Provider)> + Clone {
        self.models.iter().map(|m| (m.name.as_str(), m.provider))
    }

    /// The Live that every team has until its file says otherwise.
    pub fn live(&self) -> Option<Picked> {
        let mut live = Picked::of_session(self.session.live.clone()?);
        let class = live.file.known().ok();
        if let Some(speaks) = self.speaks.filter(|_| {
            let speak = |class: Arc<Class>| class.param(SPEAK).is_some();
            class.is_some_and(speak)
        }) {
            let params = &mut live.file.params;
            params.entry(SPEAK.into()).or_insert(json!(speaks));
        }
        Some(live)
    }

    pub fn python(&self) -> Files<'_> {
        Files::of(&self.in_use, &self.folder)
    }

    /// What the values of a file may name.
    pub fn there(&self) -> There<'_> {
        There {
            folder: Some(&self.folder),
            ..self.in_use.there()
        }
    }

    pub fn picked(&self, name: &str) -> Result<Picked, String> {
        self.python().needs(name, &self.there())?;
        Picked::find(&self.there(), name)
    }

    /// The team in use, where one is named.
    fn team(&self) -> Result<Option<Picked>, String> {
        let name = self.in_use.name.as_deref();
        name.map(|name| self.picked(name)).transpose()
    }

    /// The team in use, when it has a class or a part of the Python file `file`, itself or in one that
    /// does a part in it.
    fn runs(&self, file: &str) -> Option<&String> {
        self.in_use.name.as_ref().filter(|name| {
            let its = |class: &str| python::file_of(class) == Some(file);
            let of_it = |file: File| its(&file.class) || file.parts().iter().any(|part| its(part));
            let there = files::find(Some(&self.folder), name);
            its(name) || there.is_ok_and(|(file, _)| of_it(file)) || {
                let there = self.there();
                let whole = self.picked(name);
                let whole = whole.and_then(|picked| picked.whole(&there, &[]));
                let of_it = |one: &&Chosen| {
                    let picks = |p: &Parameter| p.picks(one.params.get(&p.name)?).map(its);
                    its(&one.class) || one.declared.params.iter().any(|p| picks(p) == Some(true))
                };
                whole.is_ok_and(|whole| whole.all().iter().any(of_it))
            }
        })
    }

    /// The file `name` with all it is made of, when it can do a part in those of the names `above`.
    fn whole(&self, picked: &Picked, above: &[&str]) -> Result<Chosen, String> {
        let whole = picked.whole(&self.there(), above)?;
        for one in whole.all() {
            check(one, self.providers())?;
        }
        Ok(whole)
    }

    /// Whether nothing is wrong with a file by itself.
    pub fn usable(&self, picked: &Picked) -> bool {
        let class = picked.file.class(picked.mode);
        class.is_ok_and(|class| self.problems(&class, picked).is_empty())
    }

    /// The session with the team in use, or with `draft` in its place: that one is not held up by what
    /// the session says of Live when this still wants something itself.
    pub fn compile(&self, draft: Option<&Picked>) -> Result<Config, String> {
        let team = match draft {
            Some(draft) => Some(draft.clone()),
            None => self.team()?,
        };
        let counts = |live: &Picked| match draft {
            Some(draft) => draft.file.live.is_some() || self.usable(live),
            None => true,
        };
        let live = self.live().filter(counts);
        let mut config: Config =
            serde_path_to_error::deserialize(self.written.clone()).map_err(|e| {
                let why = format!("session.{}: {}", e.path(), e.inner());
                crate::unread(&self.written, why).shown()
            })?;
        config.live = live.map(|live| live.file.into());
        let config = config.arranged(team, &self.there())?.resolve()?;
        let providers = with_used(&self.models, &config)?;
        let providers = providers.iter().map(|m| (m.name.as_str(), m.provider));
        for chosen in config.chosen.iter().flat_map(Chosen::all) {
            check(chosen, providers.clone())?;
        }
        let config = with_live(config, providers.clone())?;
        crate::no_decision_model_writes(&config, providers.clone())?;
        crate::fits::check(&config, providers)?;
        Ok(config)
    }

    /// What is wrong with the values `given` of `class` in the file `of`, by name.
    pub fn wrong(
        &self,
        class: &Class,
        given: &BTreeMap<String, Value>,
        of: &Picked,
    ) -> BTreeMap<String, Wording> {
        let mut problems = class.problems(given);
        let values = class.meant(given);
        for param in &class.params {
            let Some(value) = values.get(&param.name) else {
                continue;
            };
            if let Some((name, wrong)) = self.model_wrong(param, value, of) {
                problems.entry(name).or_insert(wrong);
            }
        }
        problems
    }

    /// Why a value names a model there is not, or one that cannot do this, with the name of the value
    /// that says so: one of a part's own where that names it.
    pub fn model_wrong(
        &self,
        param: &Parameter,
        value: &Value,
        of: &Picked,
    ) -> Option<(String, Wording)> {
        let team = |name: &str| {
            let picked = self.there().team(name).transpose()?;
            Some(picked.and_then(|picked| {
                of.file.known()?.may_have(&picked)?;
                self.whole(&picked, &[&of.name]).map(|_| ())
            }))
        };
        let title = |name: &str| self.title(name);
        let wrong = model_wrong(param, value, self.providers(), team, title);
        // One that the file came with from another computer.
        let away = |(_, _, model): &(String, Kind, &str)| of.file.models.contains_key(*model);
        match param.named(value).into_iter().find(away) {
            Some((name, _, id)) => {
                let away = say!("wrong.missing_model", title = called(id), id = id);
                Some((name, away))
            }
            None => wrong.or_else(|| Some((param.name.clone(), self.pace_wrong(param, value)?))),
        }
    }

    /// Faster answers were asked of a model whose provider has none.
    fn pace_wrong(&self, param: &Parameter, value: &Value) -> Option<Wording> {
        let all = value.as_array().into_iter().flatten().chain([value]);
        let used = all.filter(|_| !param.named(value).is_empty());
        used.filter_map(|one| {
            let name = used::by_name(one.clone()).ok()?;
            let used = Used::of(name.get("model").unwrap_or(&name).as_str()?)?;
            let model = self.models.iter().find(|model| model.name == used.model)?;
            let failed = model.used(&used).is_err();
            failed.then(|| say!("use.no_faster", name = model.called()))
        })
        .next()
    }

    /// The files that can do a part in another, each as Settings offers it, with the names of all
    /// it is made of.
    fn others(&self, names: &[String]) -> Vec<Standin> {
        // Where a model has the name too it is that one that is meant.
        let models = |name: &&String| self.models.iter().any(|model| model.name == **name);
        let way = |name: &String| {
            let picked = Picked::find(&self.there(), name).ok()?;
            let whole = self.whole(&picked, &[]).ok()?;
            // One model by itself: the user picks that model.
            let class = &whole.declared;
            let named = (class.params.iter())
                .filter_map(|p| Some(p.kind.named(whole.params.get(&p.name)?)));
            if class.code.is_none() && named.flatten().count() < 2 {
                return None;
            }
            let (title, info) = files::titled(name, &picked.file, class);
            let way = json!({"name": name, "title": title.shown(), "info": info.shown()});
            Some(Standin {
                shown: way,
                of: whole.all().iter().map(|one| one.name.clone()).collect(),
                thinks: class.thinks(),
            })
        };
        let names = names.iter().filter(|name| !models(name));
        names.filter_map(way).collect()
    }

    /// Every team there is, as Settings shows it, and what is wrong with a file that is none.
    fn entries(&self, python: &python::All) -> (Vec<Value>, Vec<String>) {
        let own = files::names(&self.folder).into_iter();
        let own = own.filter(|name| Shipped::find(name).is_none() && !python.ids.contains(name));
        let names = SHIPPED.iter();
        let names = names.map(|s| s.name.to_owned());
        let names: Vec<_> = names.chain(python.ids.iter().cloned()).chain(own).collect();
        let others = self.others(&names);
        let parts = usable_parts(python);
        let mut entries = Vec::new();
        let mut wrong: Vec<_> = (python.wrong.iter().map(|(_, why)| why.clone())).collect();
        for name in names {
            let found = files::find(Some(&self.folder), &name);
            if let Ok((file, _)) = &found
                && python.says(&file.class)
            {
                continue;
            }
            let entry = found.and_then(|(file, path)| {
                let known = file.known().map_err(|e| match &path {
                    Some(path) => format!("{}: {e}", path.display()),
                    None => e,
                });
                // One for Live alone is a part of a team, and none by itself.
                let class = known?;
                let normal = class.modes.contains(&Mode::Normal);
                let picked = Picked {
                    mode: Mode::Normal,
                    name: name.clone(),
                    file: file.at_home(&self.there()),
                    path,
                };
                Ok(normal.then(|| self.entry(&picked, &class, &others, &parts)))
            });
            match entry {
                Ok(entry) => entries.extend(entry),
                Err(error) => wrong.push(error),
            }
        }
        (entries, wrong)
    }

    /// One of them, as it would be drawn.
    pub fn drawn(&self, picked: &Picked) -> Result<Value, String> {
        let class = picked.file.class(picked.mode)?;
        let python = self.python().all();
        let own = files::names(&self.folder).into_iter();
        let names = SHIPPED.iter().map(|s| s.name.to_owned());
        let names: Vec<_> = names.chain(python.ids.iter().cloned()).chain(own).collect();
        let (others, parts) = (self.others(&names), usable_parts(&python));
        Ok(self.entry(picked, &class, &others, &parts))
    }
}

/// The parts there are to pick from. Those of a file that may not run any more are not offered,
/// though they are still known.
fn usable_parts(python: &python::All) -> Vec<Arc<Part>> {
    let may = |part: &Arc<Part>| {
        let file = python::file_of(&part.declared.id);
        file.is_none_or(|file| python.allowed.iter().any(|one| one == file))
    };
    parts().into_iter().filter(may).collect()
}

/// A file that can do a part in another.
pub(crate) struct Standin {
    /// As Settings offers it.
    pub shown: Value,
    /// The names of all it is made of.
    pub of: Vec<String>,
    /// It can also in one that says its next steps itself.
    pub thinks: bool,
}

/// Why `value` names a model there is not, or one that cannot do this. `team`: whether the file of a
/// name can stand in the place of a model, or nothing when there is none. `title`: what a model is
/// called.
fn model_wrong<'b>(
    param: &Parameter,
    value: &Value,
    providers: impl Iterator<Item = (&'b str, Provider)> + Clone,
    team: impl Fn(&str) -> Option<Result<(), String>>,
    title: impl Fn(&str) -> String,
) -> Option<(String, Wording)> {
    let wrong = |kind: Kind, model: &str| {
        let is = providers.clone().find(|(name, _)| *name == model);
        if let (None, Some(team)) = (is, team(model)) {
            let named = used::by_name(value.clone()).ok();
            let used = named.as_ref().and_then(Value::as_str).and_then(Used::of);
            return match kind {
                _ if used.is_some() => Some(say!("use.of_a_way", name = model)),
                Kind::Member | Kind::AnyModel | Kind::Members => team.err().map(Wording::from),
                _ => Some(say!("wrong.is_a_way", name = model)),
            };
        }
        match (is.map(|(_, is)| is), kind) {
            (None, _) => Some(say!("wrong.no_model", name = model)),
            (Some(is), Kind::LiveModel | Kind::AnyModel) if is.is_live() => None,
            (Some(_), Kind::LiveModel) => Some(say!("wrong.not_live", name = title(model))),
            (Some(is), _) if is.is_live() => Some(say!("wrong.is_live", name = title(model))),
            _ => None,
        }
    };
    let mut named = param.named(value).into_iter();
    named.find_map(|(name, kind, model)| Some((name, wrong(kind, model)?)))
}

/// `models`, and as more of them those that `session` uses in a way of their own.
pub(super) fn with_used(
    models: &[ModelConfig],
    session: &Config,
) -> Result<Vec<ModelConfig>, String> {
    let mut all = models.to_vec();
    for name in crate::used(session) {
        let there = |name: &str| models.iter().any(|model| model.name == name);
        // It is the name of one, and what another is called where it is used in this way.
        if there(&name) && Used::of(&name).is_some_and(|used| there(&used.model)) {
            let of = Used::model_of(&name);
            return Err(say!("use.two_meanings", name = &name, of = of).into());
        }
        if all.iter().any(|model| model.name == name) {
            continue;
        }
        if let Some(used) = Used::of(&name)
            && let Some(model) = models.iter().find(|model| model.name == used.model)
        {
            all.push(model.used(&used)?);
        }
    }
    Ok(all)
}

/// Refuses a file in use whose values name a model that is not there or cannot do this.
pub(super) fn check<'a>(
    chosen: &Chosen,
    providers: impl Iterator<Item = (&'a str, Provider)> + Clone,
) -> Result<(), String> {
    let class = &chosen.declared;
    let teams = chosen.teams.values();
    // They were looked at when it was read, and each is checked by itself.
    let team = |name: &str| {
        teams
            .clone()
            .any(|team| team.name == name)
            .then_some(Ok(()))
    };
    let wrong = class.params.iter().find_map(|param| {
        let value = chosen.params.get(&param.name)?;
        let name = |model: &str| model.to_owned();
        model_wrong(param, value, providers.clone(), team, name)
    });
    match wrong {
        None => Ok(()),
        Some((name, wrong)) => Err(format!("{}: {name}: {wrong}", chosen.place())),
    }
}

/// A resolved session, with a Live agent where one of its files names a Live model for a part that
/// an ordinary one may do as well.
pub(super) fn with_live<'a>(
    session: Config,
    providers: impl Iterator<Item = (&'a str, Provider)>,
) -> Result<Config, String> {
    let live = providers.filter(|(_, provider)| provider.is_live());
    let live: BTreeSet<_> = live.map(|(name, _)| name).collect();
    session.with_live(|model| live.contains(model))
}

impl Request {
    fn answer(self) -> Result<Value, String> {
        match self.method.as_str() {
            // What was spent today, which the budget counts, and this month.
            "budget.spent" => {
                let file = AppFile::Spent.beside(&self.config);
                return Ok(json!(Sums::read(&file, &ra_core::SystemClock)));
            }
            "models.sources" => {
                let sheet = Sheet::read(&self.config)?;
                return Ok(sheet.catalogue.sources(&sheet.models));
            }
            "models.catalogue" => return Ok(Sheet::read(&self.config)?.catalogue.shown()),
            "models.show" => {
                let of = |name: &str| read::<String>(&self.params[name]);
                let on = read(&self.params["on"])?;
                crate::catalogue::switch(&self.config, &of("source")?, &of("model")?, on)?;
                return Ok(json!({}));
            }
            "models.ask" => {
                let asked = crate::catalogue::ask(&self.config, self.params["source"].as_str())?;
                return Ok(json!({ "changed": asked }));
            }
            _ => {}
        }
        if let Some(method) = self.method.strip_prefix("models.") {
            return crate::models::answer(&self.config, method, &self.params);
        }
        if let Some(method) = self.method.strip_prefix("kept.") {
            return crate::kept::answer(&self.config, method, &self.params);
        }
        if let Some(method) = self.method.strip_prefix("memory.") {
            return crate::memory::answer(&self.config, method, &self.params);
        }
        if let Some(method) = self.method.strip_prefix("cli_agents.") {
            return crate::cli_agents::answer(&self.config, method, &self.params);
        }
        let params = &self.params;
        match self.method.as_str() {
            "team.get" => self.get(),
            "team.preview" => {
                let draft = self.draft()?;
                let sheet = Sheet::read(&self.config)?;
                let entry = sheet.drawn(&draft)?;
                let problems = entry["problems"].clone();
                let mut shown = json!({
                    "problems": problems, "takes": entry["takes"], "entry": entry,
                });
                if problems == json!({}) {
                    shown["problem"] = json!(sheet.compile(Some(&draft)).err());
                }
                Ok(shown)
            }
            "team.set" => self.set(self.draft()?),
            "team.save_as" => {
                let mut draft = self.draft()?;
                let name: String = read(&params["as"])?;
                files::check_name(&name)?;
                let sheet = Sheet::read(&self.config)?;
                if let Some(class) = params["class"].as_str() {
                    sheet.python().knows(class)?;
                    let all = ra_core::classes::all().into_iter();
                    let class = all.into_iter().find(|one| one.id == class);
                    let class = class.ok_or("there is no such class")?;
                    draft = sheet.remade(draft, &class)?;
                }
                let taken = files::names(&sheet.folder);
                let shipped = SHIPPED.iter().map(|s| s.name.to_owned());
                if taken
                    .into_iter()
                    .chain(shipped)
                    .any(|there| there.to_lowercase() == name.to_lowercase())
                {
                    return Err(say!("wrong.team_there", name = name).shown());
                }
                (draft.name, draft.path) = (name, None);
                // Under a name of the user's own it is called by that.
                (draft.file.title, draft.file.info) = (None, None);
                self.set(draft)
            }
            "team.import" => self.import(),
            "team.give" => {
                let sheet = Sheet::read(&self.config)?;
                Ok(json!({"file": sheet.give(&read::<String>(&params["name"])?)?}))
            }
            "team.rename" => {
                let of = |name: &str| read::<String>(&params[name]);
                let sheet = Sheet::read(&self.config)?;
                sheet.rename(&of("name")?, of("title")?, of("info")?)?;
                Ok(json!({}))
            }
            "team.remove" => {
                let name: String = read(&params["name"])?;
                let sheet = Sheet::read(&self.config)?;
                let path = sheet.removable(&name)?;
                if sheet.in_use.name.as_ref() == Some(&name) {
                    files::choose(&self.config, SHIPPED[0].name)?;
                }
                std::fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                Ok(json!({}))
            }
            "team.allow" => {
                let (file, hash): (String, String) =
                    (read(&params["file"])?, read(&params["hash"])?);
                Sheet::read(&self.config)?.python().is(&file, &hash)?;
                files::allow(&self.config, &file, Some(&hash))?;
                Ok(json!({}))
            }
            "team.disallow" => {
                let file: String = read(&params["file"])?;
                let sheet = Sheet::read(&self.config)?;
                if let Some(name) = sheet.runs(&file) {
                    return Err(say!("wrong.python_in_use", name = name, file = file).shown());
                }
                files::allow(&self.config, &file, None)?;
                Ok(json!({}))
            }
            // Where the user finds the team in use: its file, or the folder it would be in. Or
            // another `file` of that folder.
            "team.file" => {
                let sheet = Sheet::read(&self.config)?;
                if let Some(file) = params["file"].as_str() {
                    let within = Path::new(file).components();
                    let mut within = within.map(|one| matches!(one, Component::Normal(_)));
                    return match within.all(|one| one) {
                        true => Ok(json!({"path": sheet.folder.join(file)})),
                        false => Err(format!("{file} is none of the teams' files")),
                    };
                }
                let name = sheet.in_use.name.as_ref();
                let path = name.map(|name| files::path(&sheet.folder, name));
                let path = path.filter(|path| path.exists()).unwrap_or(sheet.folder);
                Ok(json!({ "path": path }))
            }
            "team.model" => self.main_model(),
            // For what reads which models a session has: its agents, the plan, whose questions
            // name models, and every model that is only asked about pictures of the screen, the one
            // that writes policies among them. And
            // the folder of the
            // files, which a session started from the configuration's text has to be told
            // (`session.team.folder`).
            "team.agents" => {
                let sheet = Sheet::read(&self.config)?;
                let mut config = sheet.compile(None)?;
                // Who talks in Live, as a session that starts now has it (`voices.rs`).
                let there = sheet.models.iter();
                let there: Vec<_> = there
                    .filter(|one| !sheet.catalogue.is_off(&one.name))
                    .collect();
                let mut talks = config.agents.iter_mut().find(|agent| agent.live.is_some());
                let talks = talks.as_mut().and_then(|agent| {
                    let name = Used::model_of(&agent.model).to_owned();
                    let own = sheet.models.iter().find(|one| one.name == name)?;
                    let there = there
                        .into_iter()
                        .filter(|one| one.name != name)
                        .chain([own]);
                    let other = voices::instead(&name, &there.collect::<Vec<_>>());
                    let other = other.filter(|_| sheet.arranged);
                    if let Some(other) = other {
                        agent.model.clone_from(&other.name);
                    }
                    Some(sheet.told.known(other.unwrap_or(own)))
                });
                // How each is used is said to the session alone: here they are the configuration's.
                let entry = |name: &str| match sheet.models.iter().any(|m| m.name == name) {
                    true => name.to_owned(),
                    false => Used::model_of(name).to_owned(),
                };
                let agents = config.agents.iter().map(|agent| {
                    let (model, title) = (agent.model_name().map(entry), &agent.title);
                    let mut agent = json!(agent);
                    // One without a model has its team's title.
                    (agent["model"], agent["title"]) = (json!(model), json!(title));
                    let fields = agent.as_object_mut().expect("an agent is an object");
                    fields.retain(|_, value| !value.is_null());
                    agent
                });
                let pointer = config.pointer.iter().map(|pointer| pointer.model.clone());
                // One that is an agent too is among those already.
                let agent = |name: &String| {
                    let mut models = config.agents.iter().filter_map(|a| a.model_name());
                    models.any(|model| entry(model) == entry(name))
                };
                let checks = config.written().flat_map(AnyMember::models);
                let checks = checks.filter(|name| !agent(name));
                let writes = config.policy.iter().flat_map(|it| it.models());
                let writes = writes.map(str::to_owned);
                let hand = config.held.clone().unwrap_or_default();
                let asked: BTreeSet<String> = (config.asked().chain(pointer))
                    .chain(checks)
                    .chain(writes.filter(|name| !agent(name)))
                    .chain(hand.models().map(str::to_owned))
                    .map(|name| entry(&name))
                    .collect();
                Ok(json!({
                    "agents": agents.collect::<Vec<_>>(), "team": config.checks,
                    "asked": asked, "folder": sheet.folder, "talks": talks,
                }))
            }
            other => Err(format!("there is no method {other}")),
        }
    }

    fn get(&self) -> Result<Value, String> {
        let sheet = Sheet::read(&self.config)?;
        let python = sheet.python().all();
        let (entries, wrong) = sheet.entries(&python);
        Ok(json!({
            "team": sheet.in_use.name, "entries": entries,
            "models": sheet.offers(), "problem": sheet.compile(None).err(),
            "asks": python.asks, "allowed": python.allowed, "wrong": wrong,
        }))
    }

    /// The choice `params` has: the file of that name with what they `change` and `reset` in it, or,
    /// said all at once, with its class's values as `params` have them.
    fn draft(&self) -> Result<Picked, String> {
        let sheet = Sheet::read(&self.config)?;
        let name: String = read(&self.params["name"])?;
        let mut draft = sheet.picked(&name)?;
        if let Some(params) = self.params.get("params") {
            let class = draft.file.class(Mode::Normal)?;
            draft.file.params = read(params)?;
            draft.file = draft.file.without_defaults(&class);
        }
        let change: Option<Map<String, Value>> = read(&self.params["change"])?;
        let reset: Option<Vec<String>> = read(&self.params["reset"])?;
        let (change, reset) = (change.unwrap_or_default(), reset.unwrap_or_default());
        draft = sheet.changed(draft, change, reset)?;
        sheet.python().parts(&draft.file)?;
        for name in draft.file.others(&sheet.there()) {
            sheet.python().needs(&name, &sheet.there())?;
        }
        if let Some(shipped) = Shipped::find(&name).map(Shipped::file)
            && shipped.class == draft.file.class
        {
            draft.file.params.extend(shipped.params);
        }
        Ok(draft)
    }

    /// Makes a model the main one of the team in use, or with `live` the one that talks in Live: there where
    /// that team says who does, or else for every team.
    fn main_model(&self) -> Result<Value, String> {
        let model = self.params["model"].clone();
        let sheet = Sheet::read(&self.config)?;
        if self.params["live"] != true {
            let name = sheet.in_use.name.as_deref();
            let mut draft = sheet.picked(name.unwrap_or(SHIPPED[0].name))?;
            let class = draft.file.class(Mode::Normal)?;
            let main = class.main(Mode::Normal).ok_or_else(|| {
                let name = &draft.name;
                say!("wrong.own_model", name = name).shown()
            })?;
            draft.file.params.insert(main.name.clone(), model);
            return self.set(draft);
        }
        if let Ok(Some(team)) = sheet.team()
            && let Some(own) = &team.file.live
            && let Some(talks) = sheet.live_class(&team).main(Mode::Live)
            && own.params.contains_key(&talks.name)
        {
            let change = [(crate::entry::named(crate::entry::LIVE, &talks.name), model)];
            let team = sheet.changed(team, change.into_iter().collect(), Vec::new())?;
            return self.set(team);
        }
        let mut live = Picked::of_session(match &sheet.session.live {
            Some(live) => live.clone(),
            None => sheet.usual_live(),
        });
        let class = live.file.class(Mode::Live)?;
        let talks = class.main(Mode::Live).expect("a class for Live has one");
        live.file.params.insert(talks.name.clone(), model);
        sees_to(&class, sheet.problems(&class, &live))?;
        let live: LiveBlock = live.file.into();
        let mut with = Sheet::read(&self.config)?;
        with.session.live = Some(live.clone());
        with.written["live"] = json!(live);
        self.adds_used(&with, &with.compile(None)?)?;
        files::say_live(&self.config, &live)?;
        Ok(json!({}))
    }

    /// Writes the choice: its file, when it is not there as it is, and its name in the
    /// configuration. Nothing is written unless a session could start with it.
    fn set(&self, draft: Picked) -> Result<Value, String> {
        let sheet = Sheet::read(&self.config)?;
        let class = draft.file.class(draft.mode)?;
        sees_to(&class, sheet.problems(&class, &draft))?;
        self.adds_used(&sheet, &sheet.compile(Some(&draft))?)?;
        let there = files::find(Some(&sheet.folder), &draft.name);
        // Not as the app has it, nor as the user has it already.
        if there.map_or(true, |(file, _)| file != draft.file) {
            files::save(&sheet.folder, &draft.name, &draft.file)?;
        }
        files::choose(&self.config, &draft.name)?;
        Ok(json!({}))
    }

    /// Writes the models of the catalogue that work in `session` for the first time into the configuration.
    fn adds_used(&self, sheet: &Sheet, session: &Config) -> Result<(), String> {
        let used = crate::used(session);
        let is_used = |new: &&Value| {
            used.iter()
                .any(|name| new["name"].as_str() == Some(Used::model_of(name)))
        };
        let new: Vec<_> = sheet.new.iter().filter(is_used).cloned().collect();
        match new.is_empty() {
            true => Ok(()),
            false => crate::catalogue::add(&self.config, &new),
        }
    }

    /// Adds a file somebody made to the choices, under its own name. It is not chosen with that.
    fn import(&self) -> Result<Value, String> {
        let wanted: String = read(&self.params["name"])?;
        let text: String = read(&self.params["text"])?;
        if wanted.ends_with(files::PYTHON) {
            // Nothing of it runs before the user's yes, so nothing more is known of it.
            let folder = Sheet::read(&self.config)?.folder;
            let file = files::add_python(&folder, &wanted, &text)?;
            return Ok(json!({"name": file}));
        }
        let wrong = |e: String| format!("{wanted} was not added: {e}.");
        let file = File::read(&text)
            .map_err(|_| wrong("it does not say how models work together".into()))?;
        let sheet = Sheet::read(&self.config)?;
        sheet.python().knows(&file.class)?;
        sheet.python().parts(&file)?;
        let class = file.known().map_err(wrong)?;
        // Models may be missing: those of whoever made it are left for the user to choose.
        for (name, value) in &file.params {
            let param = class.param(name);
            let param = param.ok_or_else(|| wrong(format!("there is no value called {name}")))?;
            param.check(value).map_err(wrong)?;
        }
        let file = crate::change::as_a_team(file, &class);
        let with = file.put_over(sheet.session.clone()).map_err(wrong)?;
        with.limits.check().map_err(wrong)?;
        let name = files::add(&sheet.folder, &wanted, &file)?;
        let missing = file.at_home(&sheet.there()).models.into_keys();
        let missing: Vec<_> = missing
            .map(|id| json!({"model": id, "title": called(&id)}))
            .collect();
        Ok(json!({"name": name, "missing": missing}))
    }
}

/// What is wrong with the values of `class`, each under its title, as one error.
fn sees_to(class: &Class, problems: BTreeMap<String, Wording>) -> Result<(), String> {
    let titled = |(name, wrong): (String, Wording)| {
        // Of a part's own value: under the part's title.
        let (of, own) = name.split_once('.').unwrap_or((&name, ""));
        let title = match class.param(of) {
            Some(param) => param.title.shown(),
            None => return format!("{name}: {}", wrong.shown()),
        };
        match own {
            "" => format!("{title}: {}", wrong.shown()),
            own => format!("{title}, {own}: {}", wrong.shown()),
        }
    };
    match problems.is_empty() {
        true => Ok(()),
        false => Err(problems
            .into_iter()
            .map(titled)
            .collect::<Vec<_>>()
            .join(" ")),
    }
}
