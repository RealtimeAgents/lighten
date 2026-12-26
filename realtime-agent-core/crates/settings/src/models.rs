//! The models a user adds in Settings: those a server of their own has, with a key or without, and
//! decision models. Each is an entry of the configuration's `models`; every other byte of the file
//! stays as it is. A key is the shell's to keep: here is only the name it is kept under.

use std::collections::BTreeMap;
use std::path::Path;

use ra_core::PolicyConfig;
use ra_core::classes::blocks::LiveBlock;
use ra_core::classes::files::{self, InUse, Picked};
use ra_core::classes::hand::choose_title;
use ra_core::classes::text::{List, Object};
use ra_core::classes::{Class, HandConfig, Parameter, There};
use ra_model::used::Used;
use ra_model::{
    Account, Address, ModelConfig, Observation, Prices, Provider, Servers, Thresholds, merge,
};
use ra_protocol::app_files::AppFile;
use ra_words::{Wording, say};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

use crate::check::{ModelCheck, check};
use crate::offers::sees;

/// How long a model may take.
const USUAL: &str = r#"{"first_ms": 20000, "idle_ms": 20000, "total_ms": 60000}"#;
/// How long a decision model far away may take: the task waits for its answer.
const QUICK: &str = r#"{"first_ms": 3000, "idle_ms": 3000, "total_ms": 5000}"#;

/// An entry of `models`, as far as it is read here.
#[derive(Debug, Clone, Deserialize)]
struct Entry {
    name: String,
    provider: Provider,
    base_url: String,
    model: String,
    #[serde(default)]
    api_key_env: Option<String>,
    #[serde(default)]
    observation: Option<Observation>,
    #[serde(default)]
    thresholds: Option<Thresholds>,
    #[serde(default)]
    prices: Option<Prices>,
}

impl Entry {
    /// One that Settings adds, changes and removes here; the others are its accounts'.
    fn is_added(&self) -> bool {
        let writes = matches!(
            self.provider,
            Provider::OpenaiChat
                | Provider::OpenaiResponses
                | Provider::Anthropic
                | Provider::Ollama
        );
        self.provider.decides() || (writes && !self.has_an_accounts_key())
    }

    /// It is asked at an account's server with the key of that account, not with one typed for it.
    fn has_an_accounts_key(&self) -> bool {
        let key = self.api_key_env.as_ref();
        let there = |account: &Account| {
            account.providers.contains(&self.provider) && account.is_at(&self.base_url)
        };
        key.is_some_and(|key| !is_own(key, &self.name)) && Account::all().iter().any(there)
    }
}

/// Whether a model is given pictures: `shown` is what its entry says it is shown.
fn takes_pictures(shown: Option<Observation>, model: &str) -> bool {
    shown.unwrap_or_else(|| Observation::usual(model)) != Observation::A11yTree
}

/// What the user typed for one.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wanted {
    /// The one to change. Left out: another is added.
    #[serde(default)]
    name: Option<String>,
    /// How a server of the user's is spoken with, one of `formats` of `servers.json`, or a decision
    /// model's.
    provider: Provider,
    address: String,
    /// Its server's name for it.
    model: String,
    /// Whether it takes pictures, as a check found out; a decision model is only asked about one.
    #[serde(default)]
    pictures: Option<bool>,
    /// Whether it thinks before it writes, as a check found out.
    #[serde(default)]
    thinks: bool,
    #[serde(default)]
    thresholds: Option<Thresholds>,
    /// What a million tokens cost; left out, that stays as it is.
    #[serde(default, deserialize_with = "given")]
    prices: Option<Option<Price>>,
    /// A key was typed for it.
    #[serde(default)]
    key: bool,
    /// Before that key is kept, for a check: the environment variable it is under meanwhile.
    #[serde(default)]
    typed_in: Option<String>,
}

/// A server that is asked for its models.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Server {
    provider: Provider,
    address: String,
    /// The model in whose form it is asked for.
    #[serde(default)]
    name: Option<String>,
    /// As [`Wanted::typed_in`].
    #[serde(default)]
    typed_in: Option<String>,
}

/// Dollars per million tokens.
#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct Price {
    input: f64,
    output: f64,
}

/// A field that is there: null is `None` inside.
fn given<'de, D: Deserializer<'de>>(value: D) -> Result<Option<Option<Price>>, D::Error> {
    Option::deserialize(value).map(Some)
}

#[derive(Deserialize)]
struct Whole {
    #[serde(default)]
    models: Vec<Entry>,
    #[serde(default)]
    session: Session,
}

/// What of the session names models.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Session {
    team: Value,
    live: Value,
    hand: Option<HandConfig>,
    /// One that does not read hides no model here: what is wrong is said where a session would start.
    policy: Value,
}

fn read<T: DeserializeOwned>(value: &Value) -> Result<T, String> {
    serde_json::from_value(value.clone()).map_err(|e| e.to_string())
}

fn quoted(text: &str) -> String {
    Value::from(text).to_string()
}

fn address(text: &str) -> Result<Address, String> {
    Address::read(text).ok_or_else(|| say!("own.no_address").shown())
}

/// The titles of the values that name this model.
fn named(class: &Class, values: &BTreeMap<String, Value>, name: &str) -> Vec<Wording> {
    let named = |param: &&Parameter| {
        let all = values.get(&param.name).map(|value| param.named(value));
        (all.into_iter().flatten()).any(|(_, _, model)| model == name)
    };
    let params = class.params.iter().filter(named);
    params.map(|param| param.title.clone()).collect()
}

/// `picked`, and the files that stand in a model's place among its values and among theirs.
fn at_work(picked: Picked, there: &There) -> Vec<Picked> {
    let mut all = vec![picked];
    let mut next = 0;
    while let Some(one) = all.get(next) {
        for other in one.file.others(there) {
            if all.iter().all(|known| known.name != other)
                && let Ok(Some(team)) = there.team(&other)
            {
                all.push(team);
            }
        }
        next += 1;
    }
    all
}

/// The environment variable a key typed for the model of this name is kept under.
fn own_variable(name: &str) -> String {
    let word = |c: char| match c {
        c if c.is_ascii_alphanumeric() => c.to_ascii_uppercase(),
        _ => '_',
    };
    name.chars().map(word).collect::<String>() + "_API_KEY"
}

/// Whether a variable is one that a key typed for the model of this name is kept under.
fn is_own(variable: &str, name: &str) -> bool {
    let rest = variable.strip_prefix(&own_variable(name));
    rest.is_some_and(|rest| {
        let number = rest.strip_prefix('_');
        rest.is_empty() || number.is_some_and(|n| n.parse::<u32>().is_ok())
    })
}

/// A model as it goes into the file.
struct Saved {
    /// The whole file with it.
    text: String,
    /// It alone.
    entry: String,
    name: String,
    /// What its key is kept under.
    variable: Option<String>,
    /// What a key of its own was kept under that nothing asks for any more.
    unused: Option<String>,
}

struct Sheet<'a> {
    path: &'a Path,
    text: String,
    whole: Whole,
}

impl<'a> Sheet<'a> {
    fn read(path: &'a Path) -> Result<Self, String> {
        let wrong = |e: String| format!("{}: {e}", path.display());
        let text = std::fs::read_to_string(path).map_err(|e| wrong(e.to_string()))?;
        let whole = serde_json::from_str(&text).map_err(|e| wrong(e.to_string()))?;
        Ok(Self { path, text, whole })
    }

    fn at(&self, name: &str) -> Result<usize, String> {
        let mut models = self.whole.models.iter();
        models
            .position(|m| m.name == name && m.is_added())
            .ok_or_else(|| say!("own.no_model", name = name).shown())
    }

    /// The team in use. What is wrong with it is said where it is chosen.
    fn team(&self) -> (Option<Picked>, InUse) {
        let mut in_use: InUse = read(&self.whole.session.team).unwrap_or_default();
        let beside = || AppFile::Teams.beside(self.path);
        in_use.folder.get_or_insert_with(beside);
        let models = || self.whole.models.iter();
        in_use.models = Some(models().map(|m| m.name.clone()).collect());
        in_use.ids = Some(
            models()
                .map(|m| (m.name.clone(), m.model.clone()))
                .collect(),
        );
        let name = in_use.name.as_deref();
        let team = name.and_then(|name| Picked::find(&in_use.there(), name).ok());
        (team, in_use)
    }

    /// Every place the team in use has this model in, in the words Settings has for it.
    fn uses(&self, name: &str) -> Vec<Wording> {
        let (team, in_use) = self.team();
        let titles = |chosen: Picked| {
            let all = at_work(chosen, &in_use.there());
            let titles = all.iter().enumerate().filter_map(|(n, picked)| {
                let class = picked.file.class(picked.mode).ok()?;
                let titles = named(&class, &picked.file.params, name).into_iter();
                Some(titles.map(move |title| match n {
                    0 => title,
                    _ => say!("own.in_team", title = title, team = &picked.name),
                }))
            });
            titles.flatten().collect::<Vec<_>>()
        };
        let live: Option<LiveBlock> = read(&self.whole.session.live).unwrap_or_default();
        let live = live.map(Picked::of_session);
        let live = match &team {
            Some(team) => team.live(live),
            None => live,
        };
        let policy: Option<PolicyConfig> = read(&self.whole.session.policy).unwrap_or_default();
        let policy = match &team {
            Some(team) => team.file.policies(policy.as_ref()).ok(),
            None => policy,
        };
        let writes = policy.iter().flat_map(|policy| {
            [
                ("own.writes", &policy.model),
                ("own.improves", &policy.after_round),
            ]
        });
        let writes = writes
            .filter(|(_, model)| (model.as_deref()).is_some_and(|it| Used::model_of(it) == name))
            .map(|(title, _)| say!(title));
        let writes: Vec<_> = writes.collect();
        let worked = team
            .map(titles)
            .into_iter()
            .chain(live.map(titles))
            .flatten();
        worked.chain(self.asked(name)).chain(writes).collect()
    }

    /// Those of them where it is asked about a picture of the screen.
    fn asked(&self, name: &str) -> Vec<Wording> {
        let session = self.whole.session.hand.clone();
        let hand = match self.team().0 {
            Some(team) => team.file.helpers(session.as_ref()).unwrap_or_default(),
            None => session.unwrap_or_default(),
        };
        let mut asked = named(&hand.declared(), &hand.values(), name);
        // Several that choose are not among the values.
        let several = hand.choose().filter(|choose| choose.ask.len() > 1);
        if several.is_some_and(|choose| choose.ask.iter().any(|one| Used::model_of(one) == name)) {
            asked.push(choose_title());
        }
        asked
    }

    /// Where a yes and a no begin for a decision model that does not say itself.
    fn usual_thresholds(&self) -> Thresholds {
        let hand = self.whole.session.hand.as_ref();
        let judge = hand.and_then(|hand| hand.judge.as_ref());
        judge.map_or_else(Thresholds::default, |judge| Thresholds {
            yes: judge.yes,
            no: judge.no,
        })
    }

    /// Every model added here, as Settings shows it.
    fn get(&self) -> Value {
        let added = self.whole.models.iter().filter(|m| m.is_added());
        let shown = added.map(|m| {
            let decides = m.provider.decides();
            let thresholds = decides.then(|| m.thresholds.unwrap_or(self.usual_thresholds()));
            json!({
                "name": m.name, "provider": m.provider, "address": m.base_url, "model": m.model,
                "pictures": takes_pictures(m.observation, &m.model), "variable": m.api_key_env,
                "thresholds": thresholds,
                "uses": self.uses(&m.name).iter().map(Wording::shown).collect::<Vec<_>>(),
                "prices": m.prices.map(|p| json!({"input": p.input, "output": p.output})),
            })
        });
        json!({ "models": shown.collect::<Vec<_>>() })
    }

    /// `name`, or with the first number after it that makes it no other model's.
    fn free(&self, name: &str) -> String {
        files::numbered(name)
            .find(|name| self.whole.models.iter().all(|m| m.name != *name))
            .expect("there is always a next number")
    }

    /// The models but the one of this name whose key is kept under `variable`.
    fn others_with(&self, variable: &str, name: &str) -> impl Iterator<Item = &Entry> {
        let others = self.whole.models.iter().filter(move |m| m.name != name);
        others.filter(move |m| m.api_key_env.as_deref() == Some(variable))
    }

    /// Whether the key under `variable` was typed for this model, and no other is asked with it.
    fn only_its(&self, variable: &str, name: &str) -> bool {
        is_own(variable, name) && self.others_with(variable, name).next().is_none()
    }

    /// The variable of the key it is asked with: the one typed for it, or the one kept for its
    /// server.
    fn variable(&self, wanted: &Wanted, name: &str, there: &Address) -> Option<String> {
        if wanted.key {
            let own = own_variable(name);
            let mut all = (2..).map(|n| format!("{own}_{n}"));
            // Not one that a model on another server is asked with: that would get this key.
            let elsewhere = |variable: &String| {
                self.others_with(variable, name)
                    .any(|m| !Address::read(&m.base_url).is_some_and(|a| a.same_server(there)))
            };
            return match elsewhere(&own) {
                true => all.find(|variable| !elsewhere(variable)),
                false => Some(own),
            };
        }
        self.kept_for(there, name)
    }

    /// The variable of the key kept for the server at an address: that of a model on it, the one
    /// called `name` first. A key kept for one server never goes to another.
    fn kept_for(&self, there: &Address, name: &str) -> Option<String> {
        let models = &self.whole.models;
        let itself = models.iter().filter(|m| m.name == name);
        itself
            .chain(models)
            .filter(|m| Address::read(&m.base_url).is_some_and(|a| a.same_server(there)))
            .find_map(|m| m.api_key_env.clone())
    }

    /// The configuration with the model the user typed.
    fn with(&self, wanted: &Wanted) -> Result<Saved, String> {
        let (provider, form) = (wanted.provider, json!(wanted.provider).to_string());
        let typed = Address::completed(&wanted.address);
        let there = address(&typed)?;
        let model = wanted.model.trim();
        if model.is_empty() {
            return Err(say!("own.no_name").shown());
        }
        let models = &self.whole.models;
        let (at, name) = match &wanted.name {
            Some(name) => (self.at(name)?, name.clone()),
            None if provider.decides() => (models.len(), self.free("decisions")),
            None => (models.len(), self.free("local")),
        };
        let was = models.get(at);
        let variable = self.variable(wanted, &name, &there);

        let whole = Object::read(&self.text)?;
        let list = List::read(whole.get("models").unwrap_or("[]"))?;
        let mut entry = match list.items().nth(at) {
            Some(entry) => entry.to_owned(),
            None => {
                let limits = match (there.near(), provider.decides()) {
                    (true, _) => Servers::near_limits().to_string(),
                    (false, true) => QUICK.to_owned(),
                    (false, false) => self.limits(&list),
                };
                format!(
                    r#"{{"name": {}, "provider": {form}, "base_url": {}, "model": {}, "limits": {limits}}}"#,
                    quoted(&name),
                    quoted(&typed),
                    quoted(model),
                )
            }
        };
        let theirs = Object::read(&entry)?.get("extra").map(serde_json::from_str);
        let theirs: Option<Value> = theirs.transpose().map_err(|e| e.to_string())?;
        let has_effort = Object::read(&entry)?.get("effort").is_some();
        let mut set = |field: &str, value: Option<String>| -> Result<(), String> {
            let object = Object::read(&entry)?;
            if object.get(field) != value.as_deref() {
                entry = object.with(field, value.as_deref());
            }
            Ok(())
        };
        set("provider", Some(form))?;
        // What one way of speaking with it needs goes with that; what the user has there stays.
        let another = was.is_none_or(|was| was.provider != provider);
        let had = was.and_then(|was| Servers::extra(was.provider));
        let needs = another.then(|| Servers::extra(provider)).flatten();
        // Only a computer of the user's own writes that much for nothing.
        let room = (wanted.thinks && there.near()).then(|| Servers::thinking_room(provider));
        let kept = theirs.clone().filter(|_| !another || theirs != had);
        let extra = [needs, room, kept]
            .into_iter()
            .flatten()
            .reduce(|mut all, more| {
                merge(&mut all, more);
                all
            });
        if extra != theirs {
            set("extra", extra.map(|extra| extra.to_string()))?;
        }
        // Thinking takes long at home. A model that can leave it is told to; the check finds the others.
        let usual = ModelConfig::usual_effort(model);
        if another && provider == Provider::Ollama && !has_effort && usual.is_none() {
            set("effort", Some(quoted("none")))?;
        }
        set("model", Some(quoted(model)))?;
        if was.is_none_or(|was| was.base_url != typed) {
            set("base_url", Some(quoted(&typed)))?;
            // A proxy could not reach it.
            set("no_proxy", there.near().then(|| "true".into()))?;
        }
        set("api_key_env", variable.as_deref().map(quoted))?;
        let shown = was.and_then(|was| was.observation);
        if let Some(pictures) = wanted.pictures
            && takes_pictures(shown, model) != pictures
        {
            if let (false, Some(used)) = (pictures, self.asked(&name).first()) {
                return Err(say!("own.needs_pictures", name = &name, used = used).shown());
            }
            set("observation", (!pictures).then(|| quoted("a11y_tree")))?;
        }
        if let Some(own) = wanted.thresholds {
            let Thresholds { yes, no } = own;
            if !(0.0 <= no && no < yes && yes <= 1.0) {
                return Err(say!("own.thresholds").shown());
            }
            let differs = own != self.usual_thresholds();
            let own = differs.then(|| format!(r#"{{"yes": {yes}, "no": {no}}}"#));
            set("thresholds", own)?;
        }
        let had = was.and_then(|was| was.prices);
        if let Some(Price { input, output }) = wanted.prices.flatten() {
            let fits = |price: f64| price.is_finite() && price >= 0.0;
            if !fits(input) || !fits(output) {
                return Err(say!("own.price").shown());
            }
            // One that only the file says stays while the two shown here do.
            if had.is_none_or(|had| (had.input, had.output) != (input, output)) {
                let prices = json!({"input": input, "cached_input": input, "output": output});
                set("prices", Some(prices.to_string()))?;
            }
        } else if wanted.prices.is_some() {
            set("prices", None)?;
        }
        let text = whole.with("models", Some(&list.with(at, Some(&entry))));
        let had = was.and_then(|was| was.api_key_env.clone());
        Ok(Saved {
            text,
            entry,
            unused: had.filter(|had| Some(had) != variable.as_ref() && self.only_its(had, &name)),
            variable,
            name,
        })
    }

    /// The names of the models a server has, asked with the key that is typed or kept for it, and the
    /// address they are at, which the user may have left out a part of; or why there are none.
    fn served(&self, of: &Server) -> Result<Value, String> {
        let there = address(&Address::completed(&of.address))?;
        let kept = || self.kept_for(&there, of.name.as_deref().unwrap_or_default());
        let key = of.typed_in.clone().or_else(kept);
        let key = key.as_deref().and_then(ra_model::keys::find);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime on this thread can always be built");
        let (there, said, provider) = runtime.block_on(async {
            let key = key.as_deref();
            let (there, said) = there.found(of.provider, key).await;
            if said.is_err() || of.provider.decides() {
                return (there, said, of.provider);
            }
            match (there.is_ollama(key).await, of.provider) {
                // It speaks as the others do, too, but gives a model little room then.
                (true, _) => (there, said, Provider::Ollama),
                // Another program that is taken for it.
                (false, Provider::Ollama) => {
                    let (there, said) = there.found(Provider::OpenaiChat, key).await;
                    (there, said, Provider::OpenaiChat)
                }
                (false, provider) => (there, said, provider),
            }
        });
        Ok(match said {
            Ok(models) => {
                json!({ "models": models, "address": there.text(), "provider": provider })
            }
            Err(no) => json!({
                "models": [], "address": there.text(), "provider": provider, "kind": no.kind,
                "reason": no.why.shown(),
            }),
        })
    }

    /// Whether the model the user typed answers, as it would be in the file, which stays as it is; and
    /// whether it takes pictures, where nobody said so.
    fn check(&self, wanted: &Wanted) -> Result<Value, String> {
        let finds = wanted.pictures.is_none() && !wanted.provider.decides();
        let ask = |wanted: &Wanted| -> Result<ModelCheck, String> {
            let entry = self.with(wanted)?.entry;
            let mut model: ModelConfig = serde_json::from_str(&entry).map_err(|e| e.to_string())?;
            if wanted.typed_in.is_some() {
                model.api_key_env.clone_from(&wanted.typed_in);
            }
            if finds {
                // What was found out before may have changed.
                model.observation = None;
            }
            let tried = check(&model, None);
            Ok(match finds {
                true => tried.finding_pictures(sees(&model)),
                false => tried,
            })
        };
        let mut tried = ask(wanted)?;
        let there = address(&Address::completed(&wanted.address))?;
        if tried.thinks && there.near() {
            // Once more, with the room it gets then: whether it comes to an answer.
            let again = ask(&Wanted {
                thinks: true,
                ..wanted.clone()
            })?;
            tried = match again.thinks {
                true => ModelCheck::thinking(again),
                false => ModelCheck {
                    thinks: again.ok,
                    ..again
                },
            };
        }
        Ok(json!(tried.shown()))
    }

    /// The limits of the configuration's first model.
    fn limits(&self, list: &List) -> String {
        let first = list.items().find_map(|m| {
            let m = Object::read(m).ok()?;
            m.get("limits").map(str::to_owned)
        });
        first.unwrap_or_else(|| USUAL.into())
    }

    /// Takes one out that nothing uses. Gives what a key of its own was kept under.
    fn remove(&self, name: &str) -> Result<Option<String>, String> {
        let at = self.at(name)?;
        let whole: Value = serde_json::from_str(&self.text).expect("it was read");
        let session = whole.get("session").cloned().unwrap_or_else(|| json!({}));
        // Which models a session uses is not known when it does not read.
        let config = ra_core::Config::deserialize(&session)
            .map_err(|e| crate::unread(&session, format!("session: {e}")).shown())?;
        // Agents that are written out name theirs themselves.
        let used = crate::used(&config);
        if !config.agents.is_empty() && used.iter().any(|it| Used::model_of(it) == name) {
            return Err(say!("own.written", name = name).shown());
        }
        let uses = self.uses(name);
        let count = uses.len();
        let uses = uses.iter().map(|title| say!("own.use", title = title));
        let all = uses.reduce(|first, next| say!("own.both", first = first, next = next));
        if let Some(uses) = all {
            let why = say!("own.in_use", name = name, uses = uses, count = count);
            return Err(why.shown());
        }
        let whole = Object::read(&self.text)?;
        let list = List::read(whole.get("models").expect("the model is in it"))?;
        let text = whole.with("models", Some(&list.with(at, None)));
        files::replace(self.path, &self.text, &text)?;
        let kept = self.whole.models[at].api_key_env.clone();
        Ok(kept.filter(|variable| self.only_its(variable, name)))
    }
}

/// What `models.METHOD` answers (docs/code/bridge.md, "Models of the user's own").
pub(super) fn answer(config: &Path, method: &str, params: &Value) -> Result<Value, String> {
    let sheet = Sheet::read(config)?;
    match method {
        "get" => Ok(sheet.get()),
        "served" => sheet.served(&read(params)?),
        "check" => sheet.check(&read(params)?),
        // Before the key is kept, so that a model never waits for one that could not be.
        "variable" => Ok(json!({ "variable": sheet.with(&read(params)?)?.variable })),
        "save" => {
            let saved = sheet.with(&read(params)?)?;
            files::replace(config, &sheet.text, &saved.text)?;
            Ok(json!({ "name": saved.name, "unused": saved.unused }))
        }
        "remove" => Ok(json!({ "unused": sheet.remove(&read::<String>(&params["name"])?)? })),
        other => Err(format!("there is no method models.{other}")),
    }
}
