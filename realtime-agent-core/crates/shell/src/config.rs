//! The app's folder ([`AppFile`] says what is where in it) and its configuration file, made when there is none, as far
//! as a shell reads it itself. The rest is the core's (`ra_settings::AppConfig`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use ra_embed::SecretStore;
use ra_protocol::app_files::{self, AppFile, Part};
use ra_settings::{AppConfig, GateConfig};
use ra_words::{Wording, say};
use serde::de::{DeserializeOwned, Deserializer, Error, Visitor};
use serde_json::{Value, json};

use crate::accounts;
use crate::settings::{SHELLS_ALONE, read_by_shells};

/// The model each account starts with. Data, one file for all shells.
const FIRST_MODELS: &str = include_str!("../data/first-models.json");

pub fn first_models() -> Value {
    serde_json::from_str(FIRST_MODELS).expect("a test reads the file")
}

/// Where the models' keys are kept, by the names of the variables the models read them from.
pub trait Keys: Send + Sync {
    /// In words, for a message.
    fn place(&self) -> String;
    /// The file they are in, where they are in one that the user can look at.
    fn file(&self) -> Option<PathBuf> {
        None
    }
    fn find(&self, name: &str) -> Result<Option<String>, String>;
    /// Whether there is one. A system that asks the user before a key is read need not read it.
    fn has(&self, name: &str) -> Result<bool, String> {
        Ok(self.find(name)?.is_some())
    }
    fn save(&self, name: &str, value: &str) -> Result<(), String>;
    fn delete(&self, name: &str) -> Result<(), String>;
}

/// The sign-in with a ChatGPT plan: it is kept where the keys are, under a name of its own.
pub struct SignInAmongKeys {
    pub keys: Arc<dyn Keys>,
    pub name: &'static str,
}

impl SecretStore for SignInAmongKeys {
    fn load(&self) -> Result<Option<String>, String> {
        self.keys.find(self.name)
    }
    fn save(&self, value: &str) -> Result<(), String> {
        self.keys.save(self.name, value)
    }
    fn delete(&self) -> Result<(), String> {
        self.keys.delete(self.name)
    }
}

static MAKING: Mutex<()> = Mutex::new(());

/// The app's folder.
#[derive(Debug, Clone)]
pub struct Folder(pub PathBuf);

impl Folder {
    /// The one of the user's app.
    pub fn usual() -> Result<Self, String> {
        let home = app_files::home().map(Self);
        home.ok_or_else(|| say!("file.no_home").shown())
    }

    pub fn at(&self, place: AppFile) -> PathBuf {
        place.within(&self.0)
    }

    pub fn config(&self) -> PathBuf {
        self.at(AppFile::Config)
    }

    /// Where the records go, as `config` says; none where none are kept.
    pub fn records(&self, config: &Value) -> Option<PathBuf> {
        let named = config["records_dir"].as_str()?;
        Some(app_files::records(Path::new(named), &self.config()))
    }

    /// What the file says, but for the names in it that nothing reads ([`unread`]), and with the whole
    /// path of the records' folder; a new one is written first where there is none.
    pub fn read(&self) -> Result<Value, String> {
        let mut config = json(&self.text()?)?;
        for name in unread(&config) {
            leave_out(&mut config, &name);
        }
        if let Some(records) = self.records(&config) {
            config["records_dir"] = json!(records);
        }
        Ok(config)
    }

    /// That the file has names that nothing reads, and which, for the user; none where all is read.
    pub fn says_unread(&self) -> Option<Wording> {
        let all = unread(&json(&self.text().ok()?).ok()?).into_iter();
        let names = all.map(|place| Wording::from(place.join(".")));
        let names = names.reduce(|first, next| say!("text.names", first = first, next = next))?;
        Some(say!("file.unread", names = names))
    }

    /// What the file says, or nothing where there is none yet: that it is not there is how a first
    /// start is known, and [`Self::read`] makes one. It waits for nobody, also not for the thread that
    /// makes one now.
    pub fn read_if_there(&self) -> Value {
        // A file that does not read is said where it is needed.
        let text = std::fs::read_to_string(self.config());
        let there = text
            .ok()
            .and_then(|text| serde_json::from_str(plain(&text)).ok());
        there.unwrap_or_default()
    }

    /// The whole file in its own words.
    pub fn text(&self) -> Result<String, String> {
        let file = self.config();
        let said = |error: std::io::Error| format!("{}: {error}", file.display());
        // A new one is written in steps: whoever asks meanwhile, on another thread, waits for the
        // last.
        let making = MAKING.lock().expect("no holder panics");
        if !file.exists() {
            self.make().map_err(said)?;
            let [model, live] = accounts::recommended();
            for (talks, model) in [(false, model), (true, live)] {
                let model = &model["name"];
                self.ask("team.model", json!({"model": model, "live": talks}))?;
            }
        }
        drop(making);
        let text = std::fs::read_to_string(&file).map_err(said)?;
        Ok(plain(&text).into())
    }

    /// What a new configuration has, but for the models' team, which the
    /// library writes.
    pub fn first(&self) -> Value {
        json!({
            "models": accounts::recommended(),
            "session": {
                "team": "one",
                "budget_usd": 1.0,
            },
            "voice": {"engine": "local"},
            "records_dir": AppFile::Records.name(),
        })
    }

    fn make(&self) -> std::io::Result<()> {
        #[cfg(unix)]
        if !self.0.exists() {
            use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
            // What is in it is nobody else's: the records show what was on the screen.
            let own = 0o700;
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(own)
                .create(&self.0)?;
            std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(own))?;
        }
        std::fs::create_dir_all(Part::Config.within(&self.0))?;
        let text = serde_json::to_string_pretty(&self.first()).expect("a value is JSON");
        std::fs::write(self.config(), text + "\n")
    }

    /// Puts the folder `new` in the place of `config/`, which goes to `aside`. Nobody finds none meanwhile,
    /// which would make a new one.
    pub(crate) fn replace(&self, new: &Path, aside: &Path) -> std::io::Result<()> {
        let _making = MAKING.lock().expect("no holder panics");
        let own = Part::Config.within(&self.0);
        std::fs::create_dir_all(aside.parent().unwrap_or(aside))?;
        std::fs::rename(&own, aside)?;
        std::fs::rename(new, &own).inspect_err(|_| {
            // As it was.
            let _ = std::fs::rename(aside, &own);
        })
    }

    /// Asks the core's library about how the models work together (docs/code/bridge.md).
    pub fn ask(&self, method: &str, params: Value) -> Result<Value, String> {
        let asked = json!({"config": self.config(), "method": method, "params": params});
        ra_settings::settings(asked.to_string().as_bytes())
    }
}

/// The configuration in `text`, or why it is none, for the user.
pub(crate) fn json(text: &str) -> Result<Value, String> {
    let read = serde_json::from_str(text);
    read.map_err(|error| say!("file.no_json", why = error.to_string()).shown())
}

/// Without the byte order mark that Notepad may write, which is no JSON.
fn plain(text: &str) -> &str {
    text.trim_start_matches('\u{feff}')
}

/// The names in a configuration that nothing reads, such as a misspelt one, each after those it is
/// under: `["voice", "langauges"]`. What a part checks by itself, as a session does, is not among
/// them.
fn unread(config: &Value) -> Vec<Vec<String>> {
    /// `known`: the names in this part, each with what follows it after a dot.
    fn look(part: &Value, at: &[String], known: &[String], unread: &mut Vec<Vec<String>>) {
        for (name, value) in part.as_object().into_iter().flatten() {
            let place = [at, std::slice::from_ref(name)].concat();
            let (dotted, inside) = (place.join("."), place.join(".") + ".");
            if known.iter().any(|known| known.starts_with(&inside)) {
                look(value, &place, known, unread);
            } else if !known.contains(&dotted) {
                unread.push(place);
            }
        }
    }
    let core = fields::<AppConfig>().iter();
    let core = core.filter(|name| **name != "gate" && !SHELLS_ALONE.contains(*name));
    let gate = fields::<GateConfig>().iter();
    let known: Vec<_> = (core.map(|name| String::from(*name)))
        .chain(gate.map(|name| format!("gate.{name}")))
        .chain(read_by_shells())
        .collect();
    let mut all = Vec::new();
    look(config, &[], &known, &mut all);
    all
}

fn leave_out(config: &mut Value, place: &[String]) {
    let (name, above) = place.split_last().expect("a name is at the end");
    let part = above.iter().fold(config, |part, name| &mut part[name]);
    part.as_object_mut()
        .expect("the name was in it")
        .remove(name);
}

/// The names of the fields a `T` is read from, by its own word.
fn fields<T: DeserializeOwned>() -> &'static [&'static str] {
    struct Asks<'a>(&'a mut &'static [&'static str]);
    impl<'de> Deserializer<'de> for Asks<'_> {
        type Error = serde::de::value::Error;
        fn deserialize_struct<V: Visitor<'de>>(
            self,
            _: &'static str,
            fields: &'static [&'static str],
            _: V,
        ) -> Result<V::Value, Self::Error> {
            *self.0 = fields;
            Err(Self::Error::custom("the names are all that is wanted"))
        }
        fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Self::Error> {
            Err(Self::Error::custom("no struct"))
        }
        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf option
            unit unit_struct newtype_struct seq tuple tuple_struct map enum identifier ignored_any
        }
    }
    let mut names: &[&str] = &[];
    let _ = T::deserialize(Asks(&mut names));
    names
}

/// What the core's library knows of `models`, which it has in no file and refuses to be told one.
/// Null when it cannot say.
pub fn known(method: &str, models: Value, of: &str) -> Value {
    let asked = json!({"method": method, "params": {"models": models}});
    let known = ra_settings::settings(asked.to_string().as_bytes());
    known.map_or(Value::Null, |mut known| known[of].take())
}

/// The variables the configuration's models and its voice engine read a key from.
pub fn key_names(config: &Value) -> BTreeSet<String> {
    let models = config["models"].as_array().into_iter().flatten();
    models
        .chain([&config["voice"]["openai"]])
        .filter_map(|one| one["api_key_env"].as_str())
        .map(String::from)
        .collect()
}

/// Gives the models the keys that are kept. One that this program was started with stays.
pub fn fill_keys(config: &Value, keys: &dyn Keys) -> Result<(), String> {
    let fill = |name: &str| -> Result<(), String> {
        if ra_model::keys::find(name).is_none()
            && let Some(key) = keys.find(name)?
        {
            set_key(name, Some(&key));
        }
        Ok(())
    };
    // Those of the accounts too: Settings says which models each gives. No task needs them, so it is no
    // reason not to start that they cannot be had, as where a desktop has no keyring.
    for name in ra_settings::account_keys() {
        let _ = fill(name);
    }
    key_names(config).iter().try_for_each(|name| fill(name))
}

/// Sets a key for the sessions that start from now on.
pub fn set_key(name: &str, key: Option<&str>) {
    ra_model::keys::give(name, key);
    // The Mac app's own voice engine reads its key there. What that app opens, the system starts, with
    // nothing of this program's environment.
    #[cfg(target_os = "macos")]
    // SAFETY: it must not meet a thread that reads the environment at that moment. Keys are set as a
    // session starts and when the user gives one, and nothing else here reads it then.
    unsafe {
        match key {
            Some(key) => std::env::set_var(name, key),
            None => std::env::remove_var(name),
        }
    }
}

/// What a key that is only tried is under, with a number of its own for each time: no session reads it,
/// and of two at once neither is asked with the other's key.
const TRIED_KEY: &str = "REALTIME_AGENT_KEY_TO_CHECK_";

/// Asks something with a key that is not kept: `ask` is given the variable it is under meanwhile.
pub fn trying<T>(key: &str, ask: impl FnOnce(&str) -> T) -> T {
    static TIMES: AtomicU64 = AtomicU64::new(0);
    let variable = format!("{TRIED_KEY}{}", TIMES.fetch_add(1, Ordering::Relaxed));
    set_key(&variable, Some(key));
    let answer = ask(&variable);
    set_key(&variable, None);
    answer
}

/// A key as it was made: without the blanks, the line ends and the characters nobody sees that come along
/// when one is copied from a page or a mail. None has any of its own.
pub fn key_typed(text: Option<&str>) -> String {
    let unseen = |c: char| c.is_whitespace() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{feff}');
    let text = text.unwrap_or_default();
    text.chars().filter(|c| !unseen(*c)).collect()
}

/// `voice.engine` and the like: a text at a path of the configuration.
pub fn text<'a>(config: &'a Value, path: &str) -> Option<&'a str> {
    config.pointer(path)?.as_str()
}
