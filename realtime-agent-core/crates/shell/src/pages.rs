//! The methods of the setup's and the settings' pages that read and change the app's files and
//! keys (docs/code/bridge.md), on every system. The windows and the methods that need the
//! system are the shell's; one that is not in Rust asks these through `crates/library`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use ra_embed::SecretStore;
use ra_model::{Servers, called};
use ra_protocol::app_files::AppFile;
use ra_protocol::mcp;
use ra_words::{Wording, say};
use serde_json::{Map, Value, json};

use crate::accounts::{self, Account};
use crate::bridge::{Answer, Refused, Request};
use crate::combo::{self, Binding, Combo, bindings};
use crate::config::{Folder, Keys, fill_keys, key_typed, known, set_key, trying};
use crate::examples::Examples;
use crate::keyboard::System;
use crate::sheet::Sheet;
use crate::storage::{self, Hears};
use crate::{carried, history, settings};

pub struct Pages {
    pub system: System,
    pub folder: Folder,
    pub keys: Arc<dyn Keys>,
    /// The sign-in with a ChatGPT plan.
    pub sign_in: Arc<dyn SecretStore>,
    /// The hot keys of this system where the file names none.
    pub hotkeys: &'static combo::Usual,
    /// The records the session that runs writes.
    pub written: Mutex<Option<PathBuf>>,
    pub examples: Examples,
    /// The names of the displays there are now, the main one's first.
    pub displays: fn() -> Vec<String>,
    pub hears: Hears,
}

/// Who does the ordinary tasks: a model of the configuration, or a team that
/// stands in the main model's place, with models of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Main {
    /// The model's name, or the team's.
    pub name: String,
    /// What the team is called; none for a model.
    pub title: Option<String>,
}

impl Main {
    fn of(name: &Value, title: &Value) -> Option<Self> {
        Some(Self {
            name: name.as_str()?.into(),
            title: title.as_str().map(String::from),
        })
    }
}

/// Why no session starts: a key or a sign-in is not there.
#[derive(Debug, Clone, PartialEq)]
pub struct Lacking {
    pub words: Wording,
    /// It is the sign-in with a ChatGPT plan, or that too.
    pub sign_in: bool,
}

/// Live as a session has it.
#[derive(Debug, Clone, PartialEq)]
pub struct Talks {
    /// Its model, by its provider's name for it.
    pub model: String,
    /// The variable its key is kept under; none when it is asked without one.
    pub key: Option<String>,
    /// How long it stays on with nothing said and nothing done; none while the configuration has no
    /// agent for it, which [`Pages::add_live`] gives it.
    pub idle_off_s: Option<f64>,
    /// Whether what it says is heard; none where the agent for it does not say.
    pub speaks: Option<bool>,
    /// What its first-time sheet says of the model: `to`, `key` and `costs` of `live.ready`.
    pub sheet: Value,
    /// Who hears the user and sees the screen, by the id the yes to that is kept under.
    pub who: String,
    /// What it could talk with, in words, for whoever has no key yet.
    pub voices: String,
}

/// What another program starts to use the app through MCP: the app's own program, which has the relay in
/// it; on Windows the command, for there the app's program has no input and output.
fn relay() -> Option<PathBuf> {
    let own = std::env::current_exe().ok()?;
    match cfg!(windows) {
        true => Some(mcp::command(own.parent()?)),
        false => Some(own),
    }
}

fn done() -> Answer {
    Ok(json!({}))
}

impl Pages {
    /// None for a method that is not one of these. It may take seconds: some ask a server, or
    /// run a file of the user's.
    pub fn answer(&self, request: &Request) -> Option<Answer> {
        let params = &request.params;
        let asked = || Value::Object(params.clone());
        Some(match request.method.as_str() {
            "progress.get" => Ok(json!({"progress": self.kept()["progress"]})),
            "progress.set" => match params.get("progress") {
                Some(progress @ Value::Object(_)) => self.keep(self.is_set_up(), progress),
                _ => Err(Refused::invalid("No progress.")),
            },
            "config.get" => self.config(),
            "config.setLanguages" => self.languages(params),
            "config.useProvider" => self.use_provider(request),
            "config.addModel" => self.add_model(request),
            "config.setVoice" => self.voice(request),
            "config.setLive" => {
                let name = request.text("account").unwrap_or_default();
                match Account::live_of(name) {
                    Some(live) => self.live_with(&live).and_then(|()| done()),
                    None => Err(Refused::invalid(format!("Live has no model of {name}."))),
                }
            }
            "config.setHotkey" => self.hotkey(request),
            // The setup has no `settings.set`.
            "config.setLanguage" => {
                let value = params.get("language").unwrap_or(&Value::Null);
                self.set("language", Some(value))
            }
            "keys.save" => self.save_key(request),
            "settings.get" => self.settings(),
            "settings.set" | "settings.reset" => {
                let name = request.text("name").unwrap_or_default();
                let value = match request.method == "settings.set" {
                    true => Some(params.get("value").unwrap_or(&Value::Null)),
                    false => None,
                };
                self.set(name, value)
            }
            // The user's yes to the code of a figure, which the shell has looked at: it is for what the
            // file says now, by this hash.
            "appearance.allow" => match request.text("hash") {
                Some(hash) => self
                    .put(&["appearance", "avatar_figure_yes"], &json!(hash))
                    .and_then(|()| done()),
                None => Err(Refused::invalid("No hash.")),
            },
            "models.served" | "models.check" => self.ask_server(&request.method, params),
            "models.save" => self.save_model(params),
            "models.remove" => self
                .ask("models.remove", asked(), Refused::invalid)
                .and_then(|removed| self.forget(&removed["unused"]))
                .and_then(|()| done()),
            "team.examples" => Ok(json!({"examples": self.examples.list()})),
            "team.addExample" => {
                let file = request.text("file").unwrap_or_default();
                self.examples.text(file).and_then(|text| {
                    let params = json!({"name": file, "text": text});
                    self.ask("team.import", params, Refused::failed)
                })
            }
            "team.get" | "team.preview" | "team.set" | "team.save_as" | "team.import"
            | "team.allow" | "team.disallow" | "team.give" | "team.rename" | "team.remove"
            | "kept.list" | "kept.set" | "kept.back" | "kept.rename" | "kept.decide"
            | "kept.remove" | "kept.export" | "kept.import" | "cli_agents.known"
            | "cli_agents.check" | "models.sources" | "models.catalogue" | "models.show"
            | "models.ask" | "budget.spent" | "memory.list" | "memory.add" | "memory.set"
            | "memory.remove" => self.ask(&request.method, asked(), Refused::failed),
            "history.list" | "history.get" | "history.delete" | "history.clear"
            | "history.text" => self.history(request),
            "storage.get" => self
                .read()
                .map(|config| storage::get(&self.folder, &config, &self.hears)),
            "configuration.look" => {
                let file = request.text("file").unwrap_or_default();
                // One that cannot be looked up may be there.
                carried::look(&self.folder, file, |key| self.is_kept(key).unwrap_or(true))
            }
            "configuration.import" => carried::import(&self.folder),
            "speech.delete" => {
                let id = request.text("id").unwrap_or_default();
                let config = self.read();
                config.and_then(|it| storage::delete_model(&self.folder, &it, &self.hears, id))
            }
            _ => return None,
        })
    }

    /// Whether the change a method makes reaches a session only when one starts.
    pub fn changes_session(request: &Request) -> bool {
        match request.method.as_str() {
            "settings.set" | "settings.reset" => {
                let name = request.text("name").unwrap_or_default();
                !settings::AT_ONCE.contains(&name)
            }
            // A model added, or a file imported, is only there to be chosen.
            "models.save" => request.text("name").is_some(),
            // What is kept of policies is read each time a model is to write one.
            "config.setVoice"
            | "config.setLanguages"
            | "config.setLive"
            | "config.setHotkey"
            | "configuration.import"
            | "keys.save"
            | "chatgpt.signOut"
            | "appearance.allow"
            | "team.set"
            | "team.save_as"
            | "team.remove"
            | "team.allow" => true,
            _ => false,
        }
    }

    // How far the setup is, which its page keeps, and whether it was done.

    fn kept(&self) -> Value {
        let text = std::fs::read_to_string(self.folder.at(AppFile::Setup)).ok();
        let kept = text.and_then(|text| serde_json::from_str(&text).ok());
        kept.unwrap_or(Value::Null)
    }

    fn keep(&self, finished: bool, progress: &Value) -> Answer {
        let kept = json!({"finished": finished, "progress": progress});
        self.folder.write(AppFile::Setup, &kept.to_string())?;
        done()
    }

    pub fn is_set_up(&self) -> bool {
        self.kept()["finished"] == true
    }

    /// Whether the setup opens by itself: it was begun and never done, or nothing is there yet.
    pub fn opens_setup(&self) -> bool {
        let begun = self.kept()["progress"].is_object();
        !self.is_set_up() && (begun || !self.folder.config().exists())
    }

    /// The setup is on the screen: until it is done it opens again where it was left.
    pub fn begin_setup(&self) -> Answer {
        let progress = match &self.kept()["progress"] {
            progress @ Value::Object(_) => progress.clone(),
            _ => json!({}),
        };
        self.keep(self.is_set_up(), &progress)
    }

    pub fn finish_setup(&self) -> Answer {
        self.keep(true, &Value::Null)
    }

    // The configuration.

    fn read(&self) -> Result<Value, Refused> {
        self.folder.read().map_err(Refused::failed)
    }

    fn sheet(&self) -> Result<Sheet, Refused> {
        let text = self.folder.text().map_err(Refused::failed)?;
        Sheet::read(text).map_err(Refused::failed)
    }

    /// Asks the core's library, which reads and writes the file itself.
    fn ask(&self, method: &str, params: Value, wrong: fn(String) -> Refused) -> Answer {
        // It wants a file that is there.
        self.folder.text().map_err(Refused::failed)?;
        self.folder.ask(method, params).map_err(wrong)
    }

    /// The file of the team in use, or the folder of them all while it is as the app brings it; or
    /// `file` in that folder.
    pub fn team_file(&self, file: Option<&str>) -> Result<std::path::PathBuf, Refused> {
        let file = self.ask("team.file", json!({"file": file}), Refused::failed)?;
        Ok(file["path"].as_str().unwrap_or_default().into())
    }

    /// The agents of a session and the models that are only asked about pictures; none while the
    /// files that say so do not fit.
    fn agents(&self) -> Value {
        let agents = self.folder.ask("team.agents", json!({}));
        agents.unwrap_or(Value::Null)
    }

    /// The main model: the value of the parameter that is it in the way chosen for ordinary tasks.
    /// A configuration that lists its agents itself says it there. A way without such a parameter
    /// is it itself. None when none is chosen, and while the files that say it do not fit.
    pub fn main(&self) -> Option<Main> {
        let sheet = self.sheet().ok()?;
        let session = &sheet.root["session"];
        if session["team"].is_null() {
            let mut agents = session["agents"].as_array()?.iter();
            let main = agents.find(|agent| agent["name"] == "main")?;
            return Main::of(&main["model"], &Value::Null);
        }
        let got = self.folder.ask("team.get", json!({})).ok()?;
        let named = |all: &Value, name: &Value| {
            let mut all = all.as_array().into_iter().flatten();
            all.find(|one| one["name"] == *name).cloned()
        };
        let way = named(&got["entries"], &got["team"])?;
        // None of its models is the main one: it says the next step itself.
        let Some(main) = way["main"].as_str() else {
            return Main::of(&way["name"], &way["title"]);
        };
        // How it is used is said with it.
        let value = &way["values"][main];
        let name = value.get("model").unwrap_or(value);
        // A model is meant when both have the name.
        if sheet.models().iter().any(|model| model["name"] == *name) {
            return Main::of(name, &Value::Null);
        }
        let parameter = named(&way["params"], &json!(main)).unwrap_or_default();
        let other = named(&parameter["teams"], name).unwrap_or_default();
        Main::of(name, &other["title"])
    }

    /// What the library knows of the model Live talks with (`talks` of `team.agents`): the one
    /// chosen for Live, or who stands in for it while its key is not there; or, before there is one,
    /// the one that is added when Live is first turned on.
    fn live_model(&self, sheet: &Sheet, agents: &Value) -> Value {
        if !agents["talks"].is_null() {
            return agents["talks"].clone();
        }
        let first = Account::live();
        let theirs = sheet.models().iter().find(|model| first.matches(model));
        let entry = theirs.unwrap_or(&first.model);
        about(json!([entry]))[entry["name"].as_str().unwrap_or_default()].take()
    }

    /// What a session that starts now has for Live.
    pub fn talks(&self) -> Result<Talks, Refused> {
        let agents = self.agents();
        let about = self.live_model(&self.sheet()?, &agents);
        let mut all = agents["agents"].as_array().into_iter().flatten();
        let agent = all.find(|agent| !agent["live"].is_null());
        let text = |name: &str| about[name].as_str().unwrap_or_default().to_owned();
        let to = [&about["company"], &about["from"]];
        let to = to.into_iter().find(|to| !to.is_null());
        Ok(Talks {
            model: text("model"),
            key: about["key"].as_str().map(String::from),
            // The core's own default where the agent names none.
            idle_off_s: agent.map(|one| one["live"]["idle_off_s"].as_f64().unwrap_or(300.0)),
            speaks: agent.and_then(|one| one["live"]["speak"].as_bool()),
            sheet: json!({"to": to, "key": about["from"], "costs": about["talk_costs"]}),
            who: text("who"),
            voices: text("voices"),
        })
    }

    /// Whether the user said yes to `who` hearing them and seeing the screen.
    pub fn agreed_to(&self, who: &str) -> bool {
        let config = self.folder.read().unwrap_or_default();
        settings::agreed(&config["voice"]["live"]["consent"])
            .iter()
            .any(|one| one == who)
    }

    /// The user said yes to that.
    pub fn agree_to(&self, who: &str) -> Answer {
        let config = self.read()?;
        let mut all = settings::agreed(&config["voice"]["live"]["consent"]);
        all.push(who.into());
        self.set("live_consent", Some(&json!(all)))
    }

    /// Gives a configuration without Live what turning it on needs: the model, and the usual way to
    /// work with it.
    pub fn add_live(&self) -> Result<(), Refused> {
        self.live_with(&Account::live())
    }

    /// Has Live talk with that account's model, which is added where there is none like it. It turns
    /// nothing on.
    fn live_with(&self, live: &Account) -> Result<(), Refused> {
        let name =
            (self.folder).change(|sheet| live.alike(sheet).map_or_else(|| live.add(sheet), Ok))?;
        let params = json!({"live": true, "model": name});
        self.ask("team.model", params, Refused::failed)?;
        Ok(())
    }

    /// Whether a key is kept under this name.
    pub fn has_key(&self, variable: &str) -> bool {
        self.is_kept(variable).unwrap_or_default()
    }

    /// How the models work together in a session that starts now with `config`, as `session.get`
    /// says it: what the file says may be another by the time it is asked.
    pub fn in_use(&self, config: &Value) -> Value {
        json!({"team": team_of(config), "agents": listed(&self.agents())})
    }

    fn is_kept(&self, variable: &str) -> Result<bool, Refused> {
        let is_there = || self.keys.has(variable).map_err(Refused::failed);
        Ok(ra_model::keys::find(variable).is_some() || is_there()?)
    }

    /// Why no session starts with this configuration: the key or the sign-in that a model of its
    /// tasks is without, and where both are made.
    pub fn lacks(&self, config: &Value) -> Result<Option<Lacking>, Refused> {
        let agents = self.agents();
        let tasks = agents["agents"].as_array().into_iter().flatten();
        let tasks = tasks.filter(|agent| agent["live"].is_null());
        let models = tasks.flat_map(|agent| {
            [
                &agent["model"],
                &agent["hedge"]["model"],
                &agent["done_check"]["model"],
            ]
        });
        let asked = agents["asked"].as_array().into_iter().flatten();
        let used: Vec<&str> = models.chain(asked).filter_map(Value::as_str).collect();
        let (mut keyless, mut unsigned) = (Vec::new(), Vec::new());
        for model in config["models"].as_array().into_iter().flatten() {
            let name = model["name"].as_str().unwrap_or_default();
            if !used.contains(&name) {
                continue;
            }
            match model["api_key_env"].as_str() {
                Some(variable) if !self.is_kept(variable)? => {
                    keyless.push(say!("lacks.key", of = accounts::key_owner(model)));
                }
                _ if model["provider"] == "chatgpt" && !self.is_signed_in() => {
                    unsigned.push(say!("lacks.sign_in"));
                }
                _ => {}
            }
        }
        let fix = match (keyless.is_empty(), unsigned.is_empty()) {
            (true, true) => return Ok(None),
            (false, true) => say!("lacks.save_key"),
            (true, false) => say!("lacks.sign_in_now"),
            (false, false) => say!("lacks.do_both"),
        };
        // One key is for all of an account's models.
        keyless.dedup();
        unsigned.dedup();
        let sign_in = !unsigned.is_empty();
        keyless.extend(unsigned);
        let all =
            (keyless.into_iter()).reduce(|all, next| say!("text.and", first = all, next = next));
        let all = all.expect("something is lacking");
        Ok(Some(Lacking {
            words: say!("lacks.all", what = all, fix = fix),
            sign_in,
        }))
    }

    pub fn is_signed_in(&self) -> bool {
        self.sign_in.load().is_ok_and(|kept| kept.is_some())
    }

    fn config(&self) -> Answer {
        let sheet = self.sheet()?;
        let main = self.main();
        let entry = sheet.models().iter().find(|model| {
            let name = model["name"].as_str();
            name.is_some() && name == main.as_ref().map(|main| main.name.as_str())
        });
        let account = entry.and_then(accounts::account_of);
        // One on a server of the user's own is known to them by its server's name for it.
        let title = entry.and_then(|entry| entry["model"].as_str());
        let title = title.map(|model| match account {
            Some(_) => called(model).to_string(),
            None => model.to_string(),
        });
        let mut signed_in = Map::new();
        let kinds = accounts::key_kinds();
        let companies = kinds.as_object().into_iter().flat_map(Map::keys);
        for provider in companies.map(String::as_str).chain(["speech"]) {
            let kept = self.is_kept(&accounts::key_variable(provider, &sheet)?)?;
            signed_in.insert(provider.into(), json!(kept));
        }
        signed_in.insert("chatgpt".into(), json!(self.is_signed_in()));
        let voice = &sheet.root["voice"];
        let engine = voice["engine"].as_str().unwrap_or("local");
        let model = (engine == "local").then(|| voice["local"]["model"].clone());
        let bound = self.bindings(&sheet.root)?;
        let keys = |name| bound.iter().find(|one| one.name == name);
        let hotkeys = self.hotkeys.iter().map(|(name, _)| {
            let keys = keys(*name).map(|one| &one.text);
            (combo::word(*name).to_string(), json!(keys))
        });
        Ok(json!({
            "languages": voice["languages"],
            "provider": account,
            "model": main.map(|main| main.title.or(title).unwrap_or(main.name)),
            "recommended": crate::config::first_models()["recommended"],
            "first_models": accounts::titles(),
            "signed_in": signed_in,
            "keys_place": self.keys.place(),
            "key_pages": accounts::key_pages(),
            "key_kinds": kinds,
            "key_order": accounts::key_order(),
            "servers": Servers::offered(),
            "own_models": self.own_models()?,
            "voice": {"engine": engine, "model": model},
            "hotkeys": Map::from_iter(hotkeys),
            "live": {
                "account": self.live_model(&sheet, &self.agents())["who"],
                "offers": accounts::live_offers(),
            },
        }))
    }

    /// The hot keys `config` sets that have keys, each with them, for the shell to register.
    pub fn hotkeys(&self, config: &Value) -> Answer {
        let all = self.bindings(config)?;
        let all = all.iter();
        let all = all.map(|one| (combo::word(one.name).to_string(), json!(one.text)));
        Ok(Map::from_iter(all).into())
    }

    /// The hot keys a configuration sets, each it leaves out as this system has it.
    fn bindings(&self, config: &Value) -> Result<Vec<Binding>, Refused> {
        bindings(config, self.hotkeys, self.system).map_err(Refused::failed)
    }

    fn put(&self, path: &[&str], value: &Value) -> Result<(), Refused> {
        let put = |sheet: &mut Sheet| sheet.put(path, value).map_err(Refused::failed);
        self.folder.change(put)
    }

    fn languages(&self, params: &Map<String, Value>) -> Answer {
        let languages = params.get("languages").and_then(Value::as_array);
        let is_one = |one: &Value| one.as_str().is_some_and(|one| !one.is_empty());
        match languages.filter(|all| !all.is_empty() && all.iter().all(is_one)) {
            Some(all) => self.put(&["voice", "languages"], &json!(all))?,
            None => return Err(Refused::invalid(say!("page.pick_language"))),
        }
        done()
    }

    /// The account a request names, with its model for a key without money where it says `free`.
    fn provider(&self, request: &Request) -> Result<Account, Refused> {
        let name = request.text("provider").unwrap_or("nothing");
        let wrong = || Refused::invalid(format!("There is no provider called {name}."));
        match request.params.get("free") == Some(&json!(true)) {
            true => Account::free_of(name).ok_or_else(wrong),
            false => Account::of(name).ok_or_else(wrong)?,
        }
    }

    fn add_model(&self, request: &Request) -> Answer {
        let account = self.provider(request)?;
        let main = self.main();
        let name = self.folder.change(|sheet| account.add(sheet))?;
        let sheet = self.sheet()?;
        let mut models = sheet.models().iter();
        let works =
            models.find(|model| main.as_ref().is_some_and(|main| model["name"] == main.name));
        // The key that is there now is no good for the one that does the work.
        if works.is_some_and(|model| account.replaces(model)) {
            self.ask("team.model", json!({"model": name}), Refused::failed)?;
        }
        Ok(json!({"model": name}))
    }

    fn set(&self, name: &str, value: Option<&Value>) -> Answer {
        let first = self.folder.first();
        let set = |sheet: &mut Sheet| settings::write(name, value, &first, self.system, sheet);
        self.folder.change(set).and_then(|()| done())
    }

    fn use_provider(&self, request: &Request) -> Answer {
        // A model that is in the file already, such as one of the user's own server.
        let name = match request.text("model") {
            Some(name) => name.to_string(),
            None => {
                let account = self.provider(request)?;
                self.folder.change(|sheet| account.add(sheet))?
            }
        };
        self.ask("team.model", json!({"model": name}), Refused::failed)?;
        Ok(json!({"model": name}))
    }

    fn voice(&self, request: &Request) -> Answer {
        let engine = request.text("engine").unwrap_or_default();
        if !["local", "apple", "openai", "whisper", "off"].contains(&engine) {
            let wrong = format!("There is no voice engine called {engine}.");
            return Err(Refused::invalid(wrong));
        }
        let model = request.text("model").filter(|model| !model.is_empty());
        if engine == "local" && model.is_none() {
            return Err(Refused::invalid(say!("page.pick_speech_model")));
        }
        self.folder.change(|sheet| {
            let mut set = sheet.put(&["voice", "engine"], &json!(engine));
            if engine == "local" {
                set = set.and_then(|()| sheet.put(&["voice", "local", "model"], &json!(model)));
            }
            set.map_err(Refused::failed)
        })?;
        done()
    }

    /// Without keys it goes back to what this system has, which may be none.
    fn hotkey(&self, request: &Request) -> Answer {
        let name = request.text("name").unwrap_or("nothing");
        let mut all = self.hotkeys.iter();
        let (name, usual) = *all
            .find(|(one, _)| combo::word(*one) == name)
            .ok_or_else(|| Refused::invalid(format!("There is no hot key called {name}.")))?;
        let own = request.text("keys");
        let Some(keys) = own.or(usual) else {
            self.folder.change(|sheet| {
                let path = ["hotkeys", combo::word(name)];
                sheet.remove(&path).map_err(Refused::failed)
            })?;
            return Ok(json!({"keys": null}));
        };
        let combo = Combo::read(keys).map_err(Refused::invalid)?;
        let keys = combo::ordered(keys);
        self.folder.change(|sheet| {
            let others = self.bindings(&sheet.root)?;
            let mut others = others.iter().filter(|one| one.name != name);
            // Opening the card would answer the question on it.
            if others.any(|one| one.combo == combo)
                || combo::answering(self.system).contains(&combo)
            {
                return Err(Refused::invalid(say!("page.keys_taken")));
            }
            let path = ["hotkeys", combo::word(name)];
            sheet.put(&path, &json!(keys)).map_err(Refused::failed)
        })?;
        Ok(json!({"keys": keys}))
    }

    fn save_key(&self, request: &Request) -> Answer {
        let key = key_typed(request.text("key"));
        if key.is_empty() {
            return Err(Refused::invalid(say!("page.key_empty")));
        }
        let provider = request.text("provider").unwrap_or_default();
        let variable = accounts::key_variable(provider, &self.sheet()?)?;
        self.keep_key(&variable, &key)?;
        Ok(json!({"place": self.keys.place()}))
    }

    fn keep_key(&self, variable: &str, key: &str) -> Result<(), Refused> {
        self.keys.save(variable, key).map_err(Refused::failed)?;
        // Sessions that start now have the old one.
        set_key(variable, Some(key));
        Ok(())
    }

    // The settings.

    fn settings(&self) -> Answer {
        let sheet = self.sheet()?;
        let about = about(json!(sheet.models()));
        let models = sheet.models().iter().map(|model| {
            let about = &about[model["name"].as_str().unwrap_or_default()];
            json!({
                "name": model["name"],
                "provider": accounts::account_of(model).map_or(model["provider"].clone(), Value::from),
                "model": model["model"],
                "prices": about["prices"],
                "prices_from": about["prices_from"],
                "pictures": about["pictures"],
                "live": about["live"] == true,
                "answers": about["answers"] != false,
                "list_date": about["list_date"],
                "title": about["title"],
                "from": about["from"],
                "same_as": about["same_as"],
            })
        });
        let models: Vec<Value> = models.collect();
        let agents = self.agents();
        let talks = self.live_model(&sheet, &agents);
        // Null for one that is asked without a key.
        let kept = talks["key"].as_str();
        let kept = kept.map(|key| self.is_kept(key)).transpose()?;
        let hotkeys = self.hotkeys.iter();
        let hotkeys = hotkeys.map(|(name, keys)| (combo::word(*name).to_string(), json!(keys)));
        Ok(json!({
            "values": settings::values(&sheet.root),
            "defaults": settings::values(&self.folder.first()),
            "pre_authorized": sheet.root["gate"]["pre_authorized"] == true,
            "displays": (self.displays)(),
            "captures_by_hand": settings::captures_by_hand(&sheet.root),
            // By their programs' names, which say what they are.
            "app_names": {},
            "agents": listed(&agents),
            "models": models,
            "live": {"model": talks["model"], "key_saved": kept},
            "added": self.added()?,
            "hotkey_defaults": Map::from_iter(hotkeys),
            "files": {
                "config": self.folder.config(),
                "records": self.folder.records(&sheet.root),
                "keys": self.keys.file().map_or("keychain", |_| "file"),
                "keys_place": self.keys.place(),
                "tools": self.tools(&sheet.root),
                // What another program starts to use the app through MCP.
                "program": relay(),
            },
        }))
    }

    /// The folder of the tools that models made for their policies: the file's, or the app's own.
    pub fn tools(&self, root: &Value) -> PathBuf {
        let own = root["session"]["policy"]["folder"].as_str();
        own.map_or_else(|| self.folder.at(AppFile::Tools), PathBuf::from)
    }

    /// The file of the user's memory: the one the configuration names, or the app's own.
    pub fn memory(&self, root: &Value) -> PathBuf {
        let own = root["session"]["memory"]["file"].as_str();
        own.map_or_else(|| self.folder.at(AppFile::Memory), PathBuf::from)
    }

    /// The file or the folder that `files.reveal` means, which the shell then shows.
    pub fn reveals(&self, request: &Request) -> Result<PathBuf, Refused> {
        let config = self.read()?;
        let (file, missing) = match request.text("name").unwrap_or_default() {
            "config" => (self.folder.config(), None),
            "records" => {
                let folder = self.folder.records(&config);
                let folder = folder.ok_or_else(|| Refused::invalid(say!("page.no_records")))?;
                (folder, None)
            }
            "tools" => (self.tools(&config), Some(say!("page.no_tools"))),
            "memory" => (self.memory(&config), Some(say!("page.no_memory"))),
            "before_import" => (self.folder.at(AppFile::Before), None),
            "team" => (self.team_file(request.text("file"))?, None),
            kind @ ("policy" | "tool") => {
                let [name, number] = ["file", "number"].map(|its| request.params.get(its));
                let one = json!({"kind": kind, "name": name, "number": number});
                let file = self.ask("kept.file", one, Refused::failed)?;
                let path = file["path"].as_str().unwrap_or_default();
                (path.into(), None)
            }
            "keys" => {
                let none = || Refused::invalid(say!("page.keys_in_keychain"));
                (self.keys.file().ok_or_else(none)?, None)
            }
            other => {
                let none = format!("There is no file called {other}.");
                return Err(Refused::invalid(none));
            }
        };
        let not_there = || say!("page.not_there", file = file.display().to_string());
        match file.exists() {
            true => Ok(file),
            false => Err(Refused::failed(missing.unwrap_or_else(not_there))),
        }
    }

    // The models the user adds.

    /// As the page shows them; whether each one's key is kept, and none's name.
    /// The names of the models on servers of the user's own: the file's, and the server's.
    fn own_models(&self) -> Result<Vec<Value>, Refused> {
        let added = self.added()?;
        let own = added.as_array().into_iter().flatten();
        let own = own.filter(|one| one["thresholds"].is_null());
        Ok(own
            .map(|one| json!({"name": one["name"], "model": one["model"]}))
            .collect())
    }

    fn added(&self) -> Result<Value, Refused> {
        // A library that cannot say has none to show.
        let known = self.folder.ask("models.get", json!({}));
        let mut models = known.map_or(Value::Null, |mut known| known["models"].take());
        for model in models.as_array_mut().into_iter().flatten() {
            let fields = model.as_object_mut().expect("a model is an object");
            let variable = fields.remove("variable").unwrap_or_default();
            let kept = variable.as_str().map(|variable| self.is_kept(variable));
            fields.insert("key".into(), json!(kept.transpose()?));
        }
        Ok(models)
    }

    /// Asks a server of the user's something, with the key that was typed for it or that it has. None is
    /// kept.
    fn ask_server(&self, method: &str, params: &Map<String, Value>) -> Answer {
        let (mut params, key) = without_key(params);
        fill_keys(&self.sheet()?.root, &*self.keys).map_err(Refused::failed)?;
        let mut ask = |variable: Option<&str>| {
            params.insert("typed_in".into(), json!(variable));
            self.ask(method, json!(params), Refused::invalid)
        };
        match key.is_empty() {
            true => ask(None),
            false => trying(&key, |variable| ask(Some(variable))),
        }
    }

    fn save_model(&self, params: &Map<String, Value>) -> Answer {
        let (mut params, key) = without_key(params);
        params.insert("key".into(), json!(!key.is_empty()));
        let asked = Value::Object(params);
        if !key.is_empty() {
            // What is wrong with the model is said here, before its key is kept.
            let answer = self.ask("models.variable", asked.clone(), Refused::invalid)?;
            let variable = answer["variable"].as_str();
            self.keep_key(variable.expect("a key that was typed has one"), &key)?;
        }
        let saved = self.ask("models.save", asked, Refused::invalid)?;
        self.forget(&saved["unused"])?;
        Ok(json!({"name": saved["name"]}))
    }

    /// Removes a key that no model has any more.
    fn forget(&self, variable: &Value) -> Result<(), Refused> {
        if let Some(variable) = variable.as_str() {
            self.keys.delete(variable).map_err(Refused::failed)?;
            set_key(variable, None);
        }
        Ok(())
    }

    /// The file with all the records have of a task, for the user to give somebody
    /// (`history.give`): the app shows it where it is.
    pub fn given(&self, request: &Request) -> Result<PathBuf, Refused> {
        let id = request.text("id").unwrap_or("nothing");
        let sheet = self.sheet()?;
        let folder = self.folder.records(&sheet.root);
        let folder = folder.ok_or_else(|| Refused::invalid(say!("page.no_task", id = id)))?;
        history::give(&folder, id, request.text("hide").unwrap_or_default())
    }

    /// The file with the page's table of tasks (`history.export`): the app shows it where it is.
    pub fn table(&self, request: &Request) -> Result<PathBuf, Refused> {
        let sheet = self.sheet()?;
        let folder = self.folder.records(&sheet.root);
        let folder = folder.ok_or_else(|| Refused::failed(say!("page.no_records")))?;
        history::export(&folder, request.text("text").unwrap_or_default())
    }

    /// The file with the user's configuration (`configuration.export`): the app shows it where it is.
    pub fn exported(&self) -> Result<PathBuf, Refused> {
        carried::export(&self.folder)
    }

    fn history(&self, request: &Request) -> Answer {
        let sheet = self.sheet()?;
        let folder = self.folder.records(&sheet.root);
        let written = self.written.lock().expect("no holder panics").clone();
        let written = written.as_deref();
        match (request.method.as_str(), folder.as_deref()) {
            ("history.list", None) => Ok(json!({"records": null, "tasks": []})),
            ("history.list", Some(folder)) => {
                Ok(json!({"records": folder, "tasks": history::list(folder, written)}))
            }
            ("history.clear", folder) => folder.map_or(Ok(json!({})), history::clear),
            (_, folder) => {
                let id = request.text("id").unwrap_or("nothing");
                let none = || Refused::invalid(say!("page.no_task", id = id));
                let folder = folder.ok_or_else(none)?;
                match request.method.as_str() {
                    "history.delete" => history::delete(folder, id),
                    "history.text" => {
                        history::text(folder, id, request.text("hide").unwrap_or_default())
                    }
                    _ => history::task(folder, id, written),
                }
            }
        }
    }
}

/// What a page typed for a model, and the key among it, empty when there is none: the library is told
/// of a key only where it is.
fn without_key(params: &Map<String, Value>) -> (Map<String, Value>, String) {
    let mut params = params.clone();
    let key = params.remove("key").unwrap_or_default();
    (params, key_typed(key.as_str()))
}

/// Speaks to the user in the language `config` names, or else in the first of the system's
/// `preferred` ones there are words for, and says so as `system.info` does.
pub fn speaks(config: &Value, preferred: &[String]) -> Value {
    let setting = &config["appearance"]["language"];
    let language = ra_words::choose(setting.as_str(), preferred);
    ra_words::speak(language);
    json!({"language": language, "setting": setting})
}

/// What is known of each of `models`, entries of the configuration, by its name.
fn about(models: Value) -> Value {
    known("models.known", models, "known")
}

/// The agents with their models, as the pages have them; one of a team without a model has the
/// team's title.
fn listed(agents: &Value) -> Value {
    let agents = agents["agents"].as_array().into_iter().flatten();
    let agents = agents.map(|agent| {
        let mut shown = json!({"name": agent["name"], "model": agent["model"]});
        if !agent["title"].is_null() {
            shown["title"] = agent["title"].clone();
        }
        shown
    });
    agents.collect()
}

/// The name of the team in use, which a configuration says alone or with more of it.
fn team_of(config: &Value) -> &Value {
    let team = &config["session"]["team"];
    team.get("name").unwrap_or(team)
}

/// `team`, a session's, as an object, for whoever has more to say of it than its name.
pub fn told(team: &mut Value) -> &mut Value {
    if let Value::String(name) = team {
        *team = json!({ "name": name });
    }
    team
}
