//! Where the user's models come from, and which of them stand in the menus of a team (`models.sources`
//! and `models.catalogue`, docs/code/bridge.md): the accounts and keys that are there, and what
//! these give. Whoever is there was asked for its list at most a day ago, or is known by what the app
//! ships; the answers wait beside the configuration, so no task and no menu needs the network. A model of
//! the catalogue gets its entry in the configuration with the first team that has it.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ra_core::classes::files;
use ra_core::classes::text::{List, Object};
use ra_model::{
    Account, ChatGpt, Cost, LetsIn, Listed, ModelConfig, Pays, Plan, Provider, Said, SecretStore,
    Speed, With, is_unfit, known_at, known_of,
};
use ra_protocol::app_files::AppFile;
use ra_words::{Wording, say};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::offers;

/// A list is asked for again by itself after so long.
const HOLDS: Duration = Duration::from_secs(24 * 60 * 60);
/// What a new entry has for its limits: a reply may take a minute.
const LIMITS: &str = r#"{"first_ms": 20000, "idle_ms": 20000, "total_ms": 60000}"#;

/// Where the ChatGPT sign-in is, which the shell says once.
static SIGN_IN: RwLock<Option<Arc<dyn SecretStore>>> = RwLock::new(None);

/// From now on the models of the user's ChatGPT plan are looked for with the sign-in kept there.
pub fn use_sign_in(store: Arc<dyn SecretStore>) {
    *SIGN_IN.write().expect("no holder panics") = Some(store);
}

fn sign_in() -> Option<Arc<dyn SecretStore>> {
    let store = SIGN_IN.read().expect("no holder panics").clone()?;
    matches!(store.load(), Ok(Some(_))).then_some(store)
}

/// The variables that the accounts' keys are kept under: a shell that has one puts it into the
/// environment, as those of the configuration's models.
pub fn account_keys() -> Vec<&'static str> {
    let keys = Account::all()
        .iter()
        .filter_map(|account| account.key.as_deref());
    keys.collect()
}

/// What an account said, and when.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Told {
    asked: u64,
    models: Vec<Listed>,
    #[serde(skip_serializing_if = "Option::is_none")]
    plan: Option<Plan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    problem: Option<String>,
}

/// Which models the user switched on and off, `ACCOUNT/MODEL` each: `catalogue` of the configuration.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Switched {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    on: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    off: Vec<String>,
}

/// A model that an account or an entry of the configuration gives.
#[derive(Debug, Clone)]
pub(crate) struct Offer {
    pub account: Option<&'static Account>,
    pub listed: Listed,
    /// The names of its entries in the configuration.
    names: Vec<String>,
    pub on: bool,
}

impl Offer {
    fn said(&self) -> Option<&'static Said> {
        Said::of(&self.listed.id)
    }

    fn title(&self) -> String {
        let listed = self.listed.title.clone();
        let called = ra_model::called(&self.listed.id);
        match called == self.listed.id {
            true => listed.unwrap_or_else(|| called.into()),
            false => called.into(),
        }
    }

    pub fn can(&self) -> Vec<&'static str> {
        let Listed { live, efforts, .. } = &self.listed;
        if *live {
            return vec!["live"];
        }
        // One that can think about what it writes.
        let writes = efforts.as_ref().is_some_and(|efforts| !efforts.is_empty());
        let can = [
            ("screen", self.listed.pictures == Some(true)),
            ("code", writes),
        ];
        can.into_iter()
            .filter(|(_, can)| *can)
            .map(|(can, _)| can)
            .collect()
    }

    pub fn speed(&self) -> Option<Speed> {
        self.said()?.speed
    }

    pub fn cost(&self) -> Option<Cost> {
        if self.listed.live {
            return Some(Cost::Running);
        }
        let by_use = self.account?.pays == Pays::Use;
        let prices = self.listed.prices.filter(|_| by_use)?;
        Some(Cost::of(prices.output))
    }

    /// `ACCOUNT/MODEL`, as `catalogue` of the configuration has it.
    fn key(&self) -> String {
        self.key_of(&self.listed.id)
    }

    fn key_of(&self, model: &str) -> String {
        let account = self.account.map(|account| account.id.as_str());
        format!("{}/{model}", account.unwrap_or_default())
    }

    /// Who made it: what its list says, or its account, or what stands before the name in its id.
    fn company(&self) -> Option<String> {
        let own = self.listed.company.clone();
        let account = || self.account?.company.clone();
        let of_id = || {
            let (maker, _) = self.listed.id.split_once('/')?;
            let mut known = Account::all().iter().filter_map(|one| one.company.as_ref());
            let known = known.find(|company| company.to_lowercase() == maker);
            Some(known.cloned().unwrap_or_else(|| maker.into()))
        };
        own.or_else(account).or_else(of_id)
    }

    /// Something here is work for it: the screen, or to talk with the user.
    fn is_of_use(&self) -> bool {
        let account = self.account.map(|account| &account.providers);
        let talks = |providers: &Vec<Provider>| providers.iter().any(|one| one.is_live());
        match self.listed.live {
            true => account.is_some_and(talks) && self.listed.pictures != Some(false),
            // What is in use here stays, whatever is known of it.
            false => {
                let fit = !self.names.is_empty() || !is_unfit(&self.listed.id);
                fit && self.listed.pictures == Some(true)
            }
        }
    }

    fn shown(&self) -> Value {
        let account = self.account;
        let said = self.said();
        json!({
            "source": account.map(|account| &account.id), "model": self.listed.id,
            "title": self.title(),
            "company": self.company(),
            "can": self.can(), "speed": self.speed(), "cost": self.cost(),
            "prices": self.listed.prices.map(|it| json!({"input": it.input, "output": it.output})),
            "note": said.and_then(|said| said.note.as_ref()).map(Wording::shown),
            "best_for": said.and_then(|said| said.best_for.as_ref()).map(Wording::shown),
            "recommended": said.is_some_and(|said| said.recommended), "on": self.on,
        })
    }

    /// The entry of the configuration it gets, under `name`.
    fn entry(&self, account: &Account, name: &str) -> Value {
        let mut entry = new_entry(account, self.listed.live);
        entry.insert("name".into(), json!(name));
        entry.insert("model".into(), json!(self.listed.id));
        entry.into()
    }
}

/// What an entry of the configuration has for any model of this account, one that is talked with or
/// another: all but its name and the model's id.
pub fn new_entry(account: &Account, live: bool) -> Map<String, Value> {
    let limits: Value = serde_json::from_str(LIMITS).expect("it is JSON");
    let mut entry = Map::from_iter([
        ("provider".into(), json!(account.provider(live))),
        ("base_url".into(), json!(account.base_url)),
        ("limits".into(), limits),
    ]);
    entry.extend(
        account
            .key
            .iter()
            .map(|key| ("api_key_env".into(), json!(key))),
    );
    entry.extend(account.entry.clone());
    entry
}

/// The id of a model without the day at its end, for one that has one: `gpt-4o-2024-08-06`,
/// `claude-haiku-4-5-20251001`.
fn undated(id: &str) -> Option<&str> {
    let is_day = |tail: &str| {
        tail.starts_with("-20") && tail.bytes().filter(u8::is_ascii_digit).count() == 8
    };
    // With dashes in it or without.
    let mut ends = [11, 9]
        .into_iter()
        .filter_map(|long| id.len().checked_sub(long));
    let at = ends.find(|at| id.get(*at..).is_some_and(is_day))?;
    Some(&id[..at])
}

/// What the user has: the accounts that are there with what they give, and the models of the
/// configuration that are of none.
pub(crate) struct Catalogue {
    said: BTreeMap<String, Told>,
    pub offers: Vec<Offer>,
}

fn is_there(account: &Account) -> bool {
    match (account.how, &account.key) {
        (LetsIn::SignIn, _) => sign_in().is_some(),
        (LetsIn::Key, key) => key
            .as_ref()
            .is_some_and(|key| ra_model::keys::find(key).is_some()),
    }
}

fn read_lists(config: &Path) -> BTreeMap<String, Told> {
    let text = std::fs::read_to_string(AppFile::ModelLists.beside(config)).ok();
    let said = text.and_then(|text| serde_json::from_str(&text).ok());
    said.unwrap_or_default()
}

/// What the app ships of an account, as long as it did not say itself.
pub fn known(account: &Account) -> Vec<Listed> {
    let own = account.models.iter().map(|id| {
        let live = Said::of(id).is_some_and(|said| said.live);
        Listed {
            live,
            pictures: Some(true),
            ..known_of(id).unwrap_or(Listed {
                id: id.clone(),
                ..Listed::default()
            })
        }
    });
    let mut known: Vec<_> = own.collect();
    // One that is talked with is of use only where the app can talk with it.
    let talks = account.provider(true).is_some();
    for listed in known_at(account) {
        if (talks || !listed.live) && known.iter().all(|one| one.id != listed.id) {
            known.push(listed);
        }
    }
    known
}

impl Catalogue {
    /// `models`: those of the configuration at `config`.
    pub fn read(config: &Path, models: &[ModelConfig], switched: &Switched) -> Self {
        let said = read_lists(config);
        let mut offers = Vec::new();
        for account in Account::all().iter().filter(|account| is_there(account)) {
            let its = said.get(&account.id).filter(|said| !said.models.is_empty());
            let mut listed = its.map_or_else(|| known(account), |said| said.models.clone());
            let own = |model: &&ModelConfig| {
                Account::of(model).is_some_and(|of| of.id == account.id)
                    && !model.provider.decides()
            };
            // One that is in use here is there, whatever the list says.
            for model in models.iter().filter(own) {
                if listed.iter().all(|one| one.id != model.model) {
                    listed.push(Listed {
                        id: model.model.clone(),
                        ..Listed::default()
                    });
                }
            }
            for mut listed in listed {
                let entries = models
                    .iter()
                    .filter(own)
                    .filter(|model| model.model == listed.id);
                let entries: Vec<_> = entries.collect();
                // What its own list does not say, the app may know.
                let known = known_of(&listed.id).unwrap_or_default();
                listed.pictures = listed.pictures.or(known.pictures);
                listed.efforts = listed.efforts.or(known.efforts);
                listed.live |= known.live;
                listed.released = listed.released.or(known.released);
                if let Some(first) = entries.first() {
                    listed.live = first.provider.is_live();
                    let sees = entries.iter().any(|entry| offers::sees(entry));
                    listed.pictures = Some(listed.pictures.unwrap_or(true) && sees);
                }
                let key = format!("{}/{}", account.id, listed.id);
                let starts_on = Said::of(&listed.id).is_some_and(Said::starts_on);
                let on = switched.on.contains(&key) || starts_on || !entries.is_empty();
                offers.push(Offer {
                    account: Some(account),
                    on: on && !switched.off.contains(&key),
                    listed,
                    names: entries.iter().map(|entry| entry.name.clone()).collect(),
                });
            }
        }
        offers.retain(Offer::is_of_use);
        // One model is one row: what one day it was is there where the plain name is not.
        let plain: Vec<_> = offers.iter().map(Offer::key).collect();
        offers.retain(|offer| {
            let of_a_day = offer
                .names
                .is_empty()
                .then(|| undated(&offer.listed.id))
                .flatten();
            of_a_day.is_none_or(|id| !plain.contains(&offer.key_of(id)))
        });
        // Ours first, then those that are on, then the newest.
        offers.sort_by_key(|offer| {
            let mut accounts = Account::all().iter();
            let place = accounts.position(|one| Some(&one.id) == offer.account.map(|it| &it.id));
            let recommended = offer.said().is_some_and(|said| said.recommended);
            (
                place,
                !recommended,
                !offer.on,
                Reverse(offer.listed.released.clone()),
            )
        });
        Self { said, offers }
    }

    /// The entries that those would get that are on and have none yet: to the menus of a team they are
    /// models like the others.
    pub fn entries(&self, models: &[ModelConfig]) -> Vec<Value> {
        let mut names: Vec<_> = models.iter().map(|model| model.name.clone()).collect();
        let mut entries = Vec::new();
        for offer in self
            .offers
            .iter()
            .filter(|offer| offer.on && offer.names.is_empty())
        {
            let Some(account) = offer.account else {
                continue;
            };
            let last = offer.listed.id.rsplit('/').next().unwrap_or_default();
            let last = last.replace(':', "-");
            let name = files::numbered(&last);
            let mut name = name.filter(|name| !names.contains(name));
            let name = name.next().expect("there is always a next number");
            entries.push(offer.entry(account, &name));
            names.push(name);
        }
        entries
    }

    /// Whether the entry of this name was switched off for the menus.
    pub fn is_off(&self, name: &str) -> bool {
        let mut offers = self.offers.iter();
        offers.any(|offer| !offer.on && offer.names.iter().any(|one| one == name))
    }

    pub fn of(&self, model: &ModelConfig) -> Option<&Offer> {
        let account = Account::of(model)?;
        self.offers.iter().find(|offer| {
            offer.listed.id == model.model && offer.account.is_some_and(|of| of.id == account.id)
        })
    }

    /// `models.sources`.
    pub fn sources(&self, models: &[ModelConfig]) -> Value {
        let accounts = Account::all().iter().map(|account| {
            let there = is_there(account);
            let its = |offer: &&Offer| offer.account.is_some_and(|of| of.id == account.id);
            let gives = there.then(|| self.offers.iter().filter(its).count());
            let said = self.said.get(&account.id).filter(|_| there);
            let plan = said.and_then(|said| said.plan.as_ref()).map(|plan| {
                let of = match plan.days {
                    0 => say!("source.hours"),
                    7 => say!("source.week"),
                    days => say!("source.days", count = days),
                };
                json!({"title": plan.title, "left": plan.left, "of": of.shown()})
            });
            json!({
                "id": account.id, "title": account.title.shown(), "how": account.how, "there": there,
                "company": account.company, "key": account.key, "key_page": account.key_page,
                "info": account.info.shown(),
                "gives": gives, "pays": account.pays, "plan": plan,
                "asked": said.map(|said| said.asked).filter(|asked| *asked > 0),
                "problem": said.and_then(|said| said.problem.as_ref()),
            })
        });
        let mut servers: BTreeMap<String, usize> = BTreeMap::new();
        for model in models.iter().filter(|model| Account::of(model).is_none()) {
            *servers.entry(model.from()).or_default() += 1;
        }
        let servers = servers.into_iter().map(|(address, gives)| {
            json!({
                "id": address, "title": say!("source.own", address = &address).shown(), "how": "server",
                "there": true, "company": null, "key": null, "key_page": null,
                "info": say!("source.own_info").shown(),
                "gives": gives, "pays": "free", "plan": null, "asked": null, "problem": null,
            })
        });
        json!({ "sources": accounts.chain(servers).collect::<Vec<_>>() })
    }

    /// `models.catalogue`.
    pub fn shown(&self) -> Value {
        json!({ "models": self.offers.iter().map(Offer::shown).collect::<Vec<_>>() })
    }
}

/// Switches a model on or off for the menus: what is so anyway is not written.
pub(crate) fn switch(path: &Path, account: &str, model: &str, on: bool) -> Result<(), String> {
    let wrong = |e: String| format!("{}: {e}", path.display());
    let text = std::fs::read_to_string(path).map_err(|e| wrong(e.to_string()))?;
    let whole: Value = serde_json::from_str(&text).map_err(|e| wrong(e.to_string()))?;
    let there = whole.get("catalogue").filter(|there| !there.is_null());
    let mut switched: Switched = match there {
        Some(there) => serde_json::from_value(there.clone()).map_err(|e| wrong(e.to_string()))?,
        None => Switched::default(),
    };
    let key = format!("{account}/{model}");
    switched.on.retain(|one| *one != key);
    switched.off.retain(|one| *one != key);
    let starts_on = Said::of(model).is_some_and(Said::starts_on);
    let has_entry = |entry: &Value| {
        let entry = serde_json::from_value::<ModelConfig>(entry.clone());
        entry.is_ok_and(|entry| {
            entry.model == model && Account::of(&entry).is_some_and(|of| of.id == account)
        })
    };
    let entries = whole["models"].as_array().into_iter().flatten();
    if on != (starts_on || entries.into_iter().any(has_entry)) {
        match on {
            true => switched.on.push(key),
            false => switched.off.push(key),
        }
    }
    let said = (switched != Switched::default()).then(|| json!(switched).to_string());
    let after = Object::read(&text)
        .map_err(wrong)?
        .with("catalogue", said.as_deref());
    files::replace(path, &text, &after)
}

/// Adds these entries to the models of the configuration at `path`.
pub(crate) fn add(path: &Path, entries: &[Value]) -> Result<(), String> {
    let wrong = |e: String| format!("{}: {e}", path.display());
    let text = std::fs::read_to_string(path).map_err(|e| wrong(e.to_string()))?;
    let with = || -> Result<String, String> {
        let whole = Object::read(&text)?;
        let mut models = whole.get("models").unwrap_or("[]").to_owned();
        for entry in entries {
            let list = List::read(&models)?;
            models = list.with(list.items().count(), Some(&entry.to_string()));
        }
        Ok(whole.with("models", Some(&models)))
    };
    files::replace(path, &text, &with().map_err(wrong)?)
}

/// Asks an account for its list anew, or without one each that is there and was not asked for a day.
/// The answer is whether any was asked.
pub(crate) fn ask(config: &Path, wanted: Option<&str>) -> Result<bool, String> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let said = read_lists(config);
    let is_due = |account: &&Account| match wanted {
        Some(wanted) => account.id == wanted,
        None => {
            let asked = said.get(&account.id).map_or(0, |said| said.asked);
            now.saturating_sub(asked) >= HOLDS.as_secs()
        }
    };
    let accounts = Account::all()
        .iter()
        .filter(|account| account.list.is_some());
    let due: Vec<_> = accounts
        .filter(is_due)
        .filter(|account| is_there(account))
        .collect();
    if due.is_empty() {
        return Ok(false);
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime on this thread can always be built");
    let mut failed = None;
    let mut all = said;
    for account in due {
        let (list, plan) = runtime.block_on(asked(account));
        let its = all.entry(account.id.clone()).or_default();
        its.asked = now;
        match list {
            Ok(models) => (its.models, its.problem) = (models, None),
            Err(why) => {
                its.problem = Some(why.shown());
                failed = its.problem.clone();
            }
        }
        its.plan = plan.or(its.plan.take());
    }
    let text = serde_json::to_string_pretty(&all).expect("names and values") + "\n";
    files::write(&AppFile::ModelLists.beside(config), &text)?;
    match failed.filter(|_| wanted.is_some()) {
        Some(why) => Err(why),
        None => Ok(true),
    }
}

async fn asked(account: &Account) -> (Result<Vec<Listed>, Wording>, Option<Plan>) {
    let base = account.base_url.as_str();
    match account.how {
        LetsIn::Key => {
            let key = account.key.as_deref().and_then(ra_model::keys::find);
            let with = key.as_deref().map_or(With::Nothing, With::Key);
            (account.models(base, with).await, None)
        }
        LetsIn::SignIn => {
            let chatgpt = sign_in().map(|store| ChatGpt::new(store, None));
            match chatgpt {
                Some(Ok(chatgpt)) => (
                    account.models(base, With::SignIn(&chatgpt)).await,
                    account.plan(base, &chatgpt).await.ok(),
                ),
                Some(Err(error)) => (Err(error.words()), None),
                None => (Err(say!("source.refused", title = &account.title)), None),
            }
        }
    }
}
