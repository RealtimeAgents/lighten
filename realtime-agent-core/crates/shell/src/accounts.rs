//! The accounts there are, as the setup and Settings offer them, on every system: all of
//! `ra_model::Account`, whose data is `crates/model/accounts.json`, and the model each starts with
//! (`first-models.json`).

use std::cmp::Reverse;

use ra_model::{Account as Known, LetsIn, Said, called, is_unfit};
use ra_settings::{ModelCheck, known_models, new_entry};
use ra_words::{Wording, say};
use serde_json::{Map, Value, json};

use crate::bridge::{Answer, Refused};
use crate::config::first_models;
use crate::sheet::Sheet;

/// An account with the model it starts with.
pub struct Account {
    of: &'static Known,
    /// That model is the one for a key which the first wants money for.
    free: bool,
    /// The configuration's entry of that model.
    pub(crate) model: Value,
}

impl Account {
    /// None for a name that is no account's.
    pub fn of(name: &str) -> Option<Result<Self, Refused>> {
        let of = Known::find(name)?;
        let said = match first_models()["accounts"][name]["entry"].take() {
            Value::Object(said) => Some(said),
            _ => first_known(of).map(|id| {
                Map::from_iter([("name".into(), json!(name)), ("model".into(), json!(id))])
            }),
        };
        let none = || Refused::failed(say!("page.no_first_model", name = called_shortly(of)));
        Some(said.map(|said| Self::new(of, false, said)).ok_or_else(none))
    }

    /// With the model for a key that the first wants money for; none where there is no such model.
    pub fn free_of(name: &str) -> Option<Self> {
        let of = Known::find(name)?;
        match first_models()["accounts"][name]["free"].take() {
            Value::Object(said) => Some(Self {
                free: true,
                ..Self::new(of, false, said)
            }),
            _ => None,
        }
    }

    /// With the model Live talks with until the user chooses another.
    pub fn live() -> Self {
        let first = lives().into_iter().next();
        first.expect("a test reads the file")
    }

    /// With the model of its that the setup offers Live with; none for one it offers none of.
    pub fn live_of(name: &str) -> Option<Self> {
        lives().into_iter().find(|one| one.of.id == name)
    }

    fn new(of: &'static Known, live: bool, said: Map<String, Value>) -> Self {
        let mut model = new_entry(of, live);
        model.extend(said);
        Self {
            of,
            free: false,
            model: model.into(),
        }
    }

    /// What the user reads for its model.
    fn title(&self) -> &str {
        called(self.model["model"].as_str().unwrap_or_default())
    }

    /// Whether `model`, an entry of a configuration, is one of this account's that is asked in the
    /// same way as the one it starts with.
    pub fn matches(&self, model: &Value) -> bool {
        model["provider"] == self.model["provider"] && is_at(self.of, model)
    }

    /// The file's first model that is spoken with in the same way, whoever's server it is on.
    pub fn alike(&self, sheet: &Sheet) -> Option<String> {
        let mut models = sheet.models().iter();
        let alike = models.find(|model| model["provider"] == self.model["provider"])?;
        alike["name"].as_str().map(String::from)
    }

    /// The name of the file's first model of the account, whichever it is.
    fn first_in(&self, sheet: &Sheet) -> Option<String> {
        let theirs = sheet.models().iter().find(|model| self.matches(model))?;
        theirs["name"].as_str().map(String::from)
    }

    /// Whether `model` does as well as this one: any of the account's that is asked in the same way,
    /// but no other for a key without money, nor the one for that for any other key.
    fn is_met_by(&self, model: &Value) -> bool {
        let is = |one: &Self| model["model"] == one.model["model"];
        self.matches(model)
            && match self.free {
                true => is(self),
                false => !Self::free_of(&self.of.id).is_some_and(|free| is(&free)),
            }
    }

    /// Whether `model` is the one that wants money, and this the one in its place.
    pub fn replaces(&self, model: &Value) -> bool {
        let first = Self::of(&self.of.id).and_then(Result::ok);
        self.free
            && self.matches(model)
            && first.is_some_and(|first| model["model"] == first.model["model"])
    }

    /// The name of its model in the file, which is added when there is none that does.
    pub fn add(&self, sheet: &mut Sheet) -> Result<String, Refused> {
        let theirs = sheet.models().iter().find(|model| self.is_met_by(model));
        if let Some(name) = theirs.and_then(|model| model["name"].as_str()) {
            return Ok(name.into());
        }
        let usual = self.model["name"].as_str().unwrap_or_default();
        let taken = |name: &str| sheet.models().iter().any(|model| model["name"] == name);
        let mut name = usual.to_string();
        let mut number = 2;
        while taken(&name) {
            name = format!("{usual}-{number}");
            number += 1;
        }
        let mut entry = self.model.clone();
        entry["name"] = json!(name);
        sheet
            .add_model(&entry.to_string())
            .map_err(Refused::failed)?;
        Ok(name)
    }
}

/// The entries of the models that a new configuration has: the one for tasks and Live's.
pub fn recommended() -> [Value; 2] {
    let recommended = first_models()["recommended"].take();
    let account = Account::of(recommended.as_str().unwrap_or_default());
    let Some(Ok(account)) = account else {
        unreachable!("a test reads the file");
    };
    [account.model, Account::live().model]
}

/// The models the setup offers Live with, each with its account.
fn lives() -> Vec<Account> {
    let mut first = first_models();
    let all = first["live"].as_array_mut().expect("a test reads the file");
    let live = |one: &mut Value| {
        let of = Known::find(one["account"].as_str()?)?;
        match one["entry"].take() {
            Value::Object(said) => Some(Account::new(of, true, said)),
            _ => None,
        }
    };
    all.iter_mut().filter_map(live).collect()
}

/// Those models as the setup shows them: whose each is, its name, and what talking with it costs.
pub fn live_offers() -> Value {
    let offer = |account: Account| {
        let model = account.model["model"].as_str().unwrap_or_default();
        let costs = Said::of(model).and_then(Said::talk_costs);
        json!({
            "account": account.of.id,
            "title": account.title(),
            "costs": costs.map(Wording::shown),
        })
    };
    lives().into_iter().map(offer).collect()
}

/// The account of the model that Live talks with until the user chooses another.
fn talks() -> &'static Known {
    Account::live().of
}

/// The model Settings would list first of what is known of an account: one this project recommends,
/// or else the newest that sees the screen and can do a task.
fn first_known(of: &Known) -> Option<String> {
    let mut all = known_models(of);
    all.retain(|one| !one.live && one.pictures == Some(true) && !is_unfit(&one.id));
    let recommended = |id: &str| Said::of(id).is_some_and(|said| said.recommended);
    all.sort_by_key(|one| Reverse((recommended(&one.id), one.released.clone())));
    all.into_iter().next().map(|one| one.id)
}

fn is_at(of: &Known, model: &Value) -> bool {
    let address = model["base_url"].as_str();
    address.is_some_and(|address| of.is_at(address))
}

/// Whether `model`, an entry of a configuration, is one of this account's that is asked in its usual
/// way: talked with, or not.
fn is_usual(of: &Known, live: bool, model: &Value) -> bool {
    let provider = of.provider(live).map(|provider| json!(provider));
    provider.is_some_and(|provider| model["provider"] == provider) && is_at(of, model)
}

/// The account an entry of a configuration belongs to.
pub fn account_of(model: &Value) -> Option<String> {
    let mut all = Known::all().iter();
    let of = all.find(|account| is_usual(account, false, model))?;
    Some(of.id.clone())
}

fn called_shortly(of: &Known) -> Wording {
    let short = of.short.as_ref();
    short.map_or_else(|| of.title.clone(), Wording::from)
}

/// Whose key `model` takes, by the name its owner has everywhere; for a server of the user's own, by
/// the model's name.
pub fn key_owner(model: &Value) -> Wording {
    let account = account_of(model).and_then(|account| Known::find(&account));
    account.map_or_else(
        || model["name"].as_str().unwrap_or_default().into(),
        called_shortly,
    )
}

/// Those whose key is kept, in the order Settings has them.
fn with_keys() -> impl Iterator<Item = &'static Known> {
    Known::all().iter().filter(|of| of.how == LetsIn::Key)
}

/// The variable a key the setup or the voice settings save is kept under: the one that the file's
/// model of the account names, or its usual one. `speech` is the server that writes down what is
/// said, OpenAI's or another that the file names.
pub fn key_variable(provider: &str, sheet: &Sheet) -> Result<String, Refused> {
    if provider == "speech" {
        let named = sheet.root["voice"]["openai"]["api_key_env"].as_str();
        return Ok(named.unwrap_or("OPENAI_API_KEY").into());
    }
    let of = with_keys().find(|of| of.id == provider);
    let of = of.ok_or_else(no_key_of)?;
    // Where Live's model is one of its own, the key is that one's first.
    let live = of.id == talks().id;
    let theirs = sheet
        .models()
        .iter()
        .find(|model| is_usual(of, live, model));
    let named = theirs.and_then(|model| model["api_key_env"].as_str());
    let named = named.or(of.key.as_deref());
    Ok(named.expect("a test reads the file").into())
}

/// Keys are kept for others only.
fn no_key_of() -> Refused {
    let names = with_keys().map(called_shortly);
    let names = names.reduce(|first, next| say!("text.names", first = first, next = next));
    let names = names.expect("a test reads the file");
    Refused::invalid(say!("page.key_of_whom", names = names))
}

/// The page of each provider where the user makes a key, by the names `keys.save` takes; of one that
/// is signed in to, where its plans are.
pub fn key_pages() -> Value {
    let page = |of: &Known| {
        let page = of.key_page.as_ref().or(of.plans_page.as_ref())?;
        Some((of.id.clone(), json!(page)))
    };
    let pages = Known::all().iter().filter_map(page);
    pages.collect::<Map<_, _>>().into()
}

/// What each of those with a key is called, how its keys begin, whether Live talks with one of its
/// models, and its host.
pub fn key_kinds() -> Value {
    let kind = |of: &'static Known| {
        let mut kind = json!({
            "title": called_shortly(of).shown(), "starts": of.key_starts,
            "live": of.provider(true).is_some(), "host": of.host(),
        });
        if !of.key_may_start.is_empty() {
            kind["may"] = json!(of.key_may_start);
        }
        (of.id.clone(), kind)
    };
    with_keys().map(kind).collect::<Map<_, _>>().into()
}

/// Those with a key, in the order the pages have them: JSON's objects have none.
pub fn key_order() -> Vec<&'static str> {
    with_keys().map(|of| of.id.as_str()).collect()
}

/// What the setup calls each account's first model.
pub fn titles() -> Value {
    let first = first_models();
    let about = |of: &Known| {
        let said = &first["accounts"][&of.id];
        let title = match &said["title"] {
            Value::Null => json!(called(&first_known(of)?)),
            title => title.clone(),
        };
        Some((of.id.clone(), json!({"title": title})))
    };
    let all = Known::all().iter().filter_map(about);
    all.collect::<Map<_, _>>().into()
}

/// What a key is good for that is kept under `variable` meanwhile: the usual model of `provider` is asked
/// with it by `ask`, which gets the configuration in `text` with that model in it, and the model's name.
/// Where that one wants money first, the account's model for such a key is asked, and `free` of the
/// answer says what the two are called, and what such a key means by the provider's terms: the key is
/// good then, whatever comes of the second.
pub fn try_key(
    text: &str,
    provider: &str,
    variable: &str,
    ask: impl Fn(Value, &str) -> Result<ModelCheck, Refused>,
) -> Answer {
    if !with_keys().any(|of| of.id == provider) {
        return Err(no_key_of());
    }
    let tried = |account: &Account| {
        let mut sheet = Sheet::read(text.into()).map_err(Refused::failed)?;
        let name = "key-to-check";
        let mut entry = account.model.clone();
        entry["name"] = json!(name);
        entry["api_key_env"] = json!(variable);
        sheet
            .add_model(&entry.to_string())
            .map_err(Refused::failed)?;
        ask(sheet.root, name)
    };
    let first = Account::of(provider).expect("it is one of them")?;
    let said = tried(&first)?;
    if said.wants_money()
        && let Some(free) = Account::free_of(provider)
    {
        let second = tried(&free)?;
        if !second.wants_money() {
            let mut answer = json!(second.shown());
            let terms = free.of.free_terms().map(Wording::shown);
            answer["free"] = json!({"title": free.title(), "first": first.title(), "terms": terms});
            return Ok(answer);
        }
    }
    Ok(json!(said.shown()))
}

/// Which model a test of a connection asks, and the configuration that has it.
///
/// With `name`, that one; with `account`, one of that account: `main` when it is one, else the
/// file's first, else the usual one, which is only in the text handed back; with neither, `main`.
pub fn to_test(
    text: String,
    account: Option<&str>,
    name: Option<&str>,
    main: Option<&str>,
) -> Result<(Value, String), Refused> {
    let mut sheet = Sheet::read(text).map_err(Refused::failed)?;
    let entry = |sheet: &Sheet, name: &str| {
        let all = sheet.models().iter();
        all.clone().find(|model| model["name"] == name).cloned()
    };
    let Some(account) = account else {
        let name = name.or(main).unwrap_or_default();
        return match entry(&sheet, name) {
            Some(_) => Ok((sheet.root, name.into())),
            None => Err(Refused::invalid(say!("page.no_model", name = name))),
        };
    };
    // Of the one that Live talks with, its key is Live's first.
    let first = match account == talks().id {
        true => Account::live(),
        false => {
            let none = || Refused::invalid(format!("There is no account called {account}."));
            Account::of(account).ok_or_else(none)??
        }
    };
    let main = main.filter(|main| entry(&sheet, main).is_some_and(|model| first.matches(&model)));
    let name = match main.map(String::from).or_else(|| first.first_in(&sheet)) {
        Some(name) => name,
        None => first.add(&mut sheet)?,
    };
    Ok((sheet.root, name))
}
