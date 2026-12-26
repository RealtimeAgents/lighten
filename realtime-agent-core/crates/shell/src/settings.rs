//! The settings the Settings page changes in the configuration file (docs/code/bridge.md,
//! "Settings in the file"): where each is, what counts while the file does not say, what it takes and
//! what the user is told of a value it does not. For every system: this is the only list of them.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

use ra_core::PolicyConfig;
use ra_settings::AppConfig;
use ra_words::say;
use serde_json::{Map, Value, json};

use crate::bridge::Refused;
use crate::keyboard::System;
use crate::sheet::Sheet;

enum Takes {
    OnOff,
    Number(Number),
    /// One of these names.
    OneOf(&'static [&'static str]),
    /// Ids of apps.
    Apps,
    /// Whom the user said yes to ([`agreed`]).
    Agreed,
    /// A display by its name, or none for the one the user's window is on.
    Display,
    /// One of the languages the app has words in, or none for the system's.
    Language,
    /// The most pixels of a picture, width and height.
    Size,
    CliAgents,
    /// The bubbles of the figure's menu.
    Bubbles,
    /// The avatar's character: the usual one, Bolt by name, or on a Mac the figure in a folder.
    Character,
}

/// What counts while the file does not say, as the file would say it.
enum Usual {
    /// What the core or the gate does then: it is theirs, and nobody writes it down again.
    Core(fn(&AppConfig) -> Value),
    /// Of what only the shells read.
    Off,
    On,
    /// The first of the names.
    First,
    /// The system's, or the app's own.
    None,
    /// Nobody has a yes.
    Nobody,
    Bubbles,
}

struct Number {
    least: f64,
    most: f64,
    whole: bool,
    /// How many of the file's units one of the page's is.
    per: f64,
}

const WHOLE: Number = Number {
    least: 0.0,
    // The core keeps it as an unsigned 32-bit number.
    most: u32::MAX as f64,
    whole: true,
    per: 1.0,
};
/// Above 0 and at most a year: the core keeps the time as a duration.
const SECONDS: Number = Number {
    least: f64::MIN_POSITIVE,
    most: 31_536_000.0,
    whole: false,
    ..WHOLE
};

struct Setting {
    name: &'static str,
    path: &'static [&'static str],
    usual: Usual,
    takes: Takes,
    /// What the user is told of a value it does not take, by the key of the words.
    wrong: &'static str,
}

const fn setting(
    name: &'static str,
    path: &'static [&'static str],
    usual: Usual,
    takes: Takes,
    wrong: &'static str,
) -> Setting {
    Setting {
        name,
        path,
        usual,
        takes,
        wrong,
    }
}

const ASKED: &str = "set.asked";
const ASKED_ABOUT_POLICIES: &str = "set.asked_about_policies";

/// Whether there are policies is each team's to say, and none of these switches says it.
const POLICY: &[&str] = &["session", "policy"];

/// What the core and the gate do while a configuration says nothing.
static CORE: LazyLock<AppConfig> = LazyLock::new(|| {
    let nothing = json!({"models": [], "session": {"policy": {}}});
    AppConfig::of(nothing, Path::new("config.json")).expect("all the rest has a default")
});

static ALL: &[Setting] = &[
    setting(
        "budget_usd",
        &["session", "budget_usd"],
        Usual::Core(|core| json!(core.session.budget_usd)),
        Takes::Number(Number {
            least: f64::MIN_POSITIVE,
            most: f64::MAX,
            whole: false,
            ..WHOLE
        }),
        "set.budget",
    ),
    setting(
        "persistent",
        &["session", "persistent"],
        Usual::Core(|core| json!(core.session.persistent)),
        Takes::OnOff,
        "set.persistent",
    ),
    setting(
        "persistent_pause_s",
        &["session", "persistent_pause_s"],
        Usual::Core(|core| json!(core.session.persistent_pause_s)),
        Takes::Number(SECONDS),
        "set.pause",
    ),
    setting(
        "records_keep_days",
        &["records_keep_days"],
        Usual::Core(|core| json!(core.records_keep_days)),
        Takes::Number(WHOLE),
        "set.days",
    ),
    setting(
        "records_max_mb",
        &["records_max_mb"],
        Usual::Core(|core| json!(core.records_max_mb)),
        Takes::Number(WHOLE),
        "set.megabytes",
    ),
    setting(
        "save_frames",
        &["save_frames"],
        Usual::Core(|core| json!(core.save_frames)),
        Takes::OnOff,
        "set.pictures",
    ),
    setting(
        "confirm_timeout_s",
        &["session", "confirm_timeout_ms"],
        Usual::Core(|core| json!(core.session.confirm_timeout_ms)),
        Takes::Number(Number {
            least: 0.001,
            most: u32::MAX as f64 / 1000.0,
            whole: false,
            per: 1000.0,
        }),
        "set.seconds",
    ),
    setting(
        "max_image",
        &["session", "capture", "max_image"],
        Usual::Core(|core| json!(core.session.capture.max_image)),
        Takes::Size,
        "set.picture_size",
    ),
    setting(
        "display",
        &["session", "capture", "display"],
        Usual::Core(|core| json!(core.session.capture.display)),
        Takes::Display,
        "set.screen",
    ),
    setting(
        "language",
        &["appearance", "language"],
        Usual::None,
        Takes::Language,
        "set.language",
    ),
    setting(
        "excluded_apps",
        &["session", "capture", "excluded_apps"],
        Usual::Core(|core| json!(core.session.capture.excluded_apps)),
        Takes::Apps,
        "set.programs",
    ),
    setting(
        "cli_agents",
        &["session", "cli_agents", "agents"],
        Usual::Nobody,
        Takes::CliAgents,
        "set.cli_agents",
    ),
    setting(
        "cli_agents_ask",
        &["session", "cli_agents", "ask_first"],
        Usual::Core(|core| json!(core.session.cli_agents.ask_first)),
        Takes::OnOff,
        "set.ask_job",
    ),
    setting(
        "browser",
        &["session", "browser", "on"],
        Usual::Core(|core| json!(core.session.browser.on)),
        Takes::OnOff,
        "set.browser",
    ),
    setting(
        "policies_ask_to_write",
        &["session", "policy", "ask_to_write"],
        Usual::Core(|core| of_policies(core, |it| it.ask_to_write)),
        Takes::OnOff,
        ASKED_ABOUT_POLICIES,
    ),
    setting(
        "policies_ask_to_keep",
        &["session", "policy", "ask_to_keep"],
        Usual::Core(|core| of_policies(core, |it| it.ask_to_keep)),
        Takes::OnOff,
        ASKED_ABOUT_POLICIES,
    ),
    setting(
        "memory",
        &["session", "memory", "on"],
        Usual::Core(|core| json!(core.session.memory.on)),
        Takes::OnOff,
        "set.memory",
    ),
    setting(
        "memory_ask",
        &["session", "memory", "ask"],
        Usual::Core(|core| json!(core.session.memory.ask)),
        Takes::OnOff,
        "set.memory_ask",
    ),
    setting(
        "phone",
        &["phone", "on"],
        Usual::Off,
        Takes::OnOff,
        "set.phone",
    ),
    setting(
        "phone_keep_awake",
        &["phone", "keep_awake"],
        Usual::On,
        Takes::OnOff,
        "set.phone_awake",
    ),
    setting(
        "mcp",
        &["mcp"],
        Usual::Core(|core| json!(core.mcp)),
        Takes::OnOff,
        "set.mcp",
    ),
    setting(
        "terminal_answers",
        &["terminal_answers"],
        Usual::Core(|core| json!(core.terminal_answers)),
        Takes::OnOff,
        "set.terminal",
    ),
    setting(
        "look_for_updates",
        &["look_for_updates"],
        Usual::Core(|core| json!(core.look_for_updates)),
        Takes::OnOff,
        "set.updates",
    ),
    setting(
        "act_in_background",
        &["gate", "act_in_background"],
        Usual::Core(|core| json!(core.gate.act_in_background)),
        Takes::OnOff,
        "set.background",
    ),
    setting(
        "borrow_pointer",
        &["gate", "borrow_pointer"],
        Usual::Core(|core| json!(core.gate.borrow_pointer)),
        Takes::OnOff,
        "set.borrow",
    ),
    setting(
        "avatar_shown",
        &["appearance", "avatar_shown"],
        Usual::First,
        Takes::OneOf(&["always", "while_running", "never"]),
        "set.avatar",
    ),
    setting(
        "cursor",
        &["appearance", "cursor"],
        Usual::On,
        Takes::OnOff,
        "set.cursor",
    ),
    setting(
        "card_expanded",
        &["appearance", "card_expanded"],
        Usual::Off,
        Takes::OnOff,
        "set.card_steps",
    ),
    setting(
        "card_time",
        &["appearance", "card_time"],
        Usual::Off,
        Takes::OnOff,
        "set.card_time",
    ),
    setting(
        "card_idle",
        &["appearance", "card_idle"],
        Usual::On,
        Takes::OnOff,
        "set.card_idle",
    ),
    setting(
        "bubbles",
        &["appearance", "bubbles"],
        Usual::Bubbles,
        Takes::Bubbles,
        "set.bubbles",
    ),
    setting(
        "text_size",
        &["appearance", "text"],
        Usual::First,
        Takes::OneOf(&["medium", "small", "large", "largest"]),
        "set.text_size",
    ),
    setting(
        "avatar_size",
        &["appearance", "avatar_size"],
        Usual::First,
        Takes::OneOf(&["medium", "small", "large"]),
        "set.avatar_size",
    ),
    setting(
        "avatar_model",
        &["appearance", "avatar_model"],
        Usual::None,
        Takes::Character,
        "set.no_avatar",
    ),
    setting(
        "live_consent",
        &["voice", "live", "consent"],
        Usual::Nobody,
        Takes::Agreed,
        "set.live_consent",
    ),
    setting(
        "talk_mode",
        &["voice", "talk"],
        Usual::First,
        Takes::OneOf(&["hold_or_tap", "hold", "tap"]),
        "set.talk",
    ),
    setting(
        "ask_quit_close",
        &["safety", "ask", "quit_close"],
        Usual::On,
        Takes::OnOff,
        ASKED,
    ),
    setting(
        "ask_terminal",
        &["safety", "ask", "terminal"],
        Usual::On,
        Takes::OnOff,
        ASKED,
    ),
    setting(
        "ask_finder_delete",
        &["safety", "ask", "finder_delete"],
        Usual::On,
        Takes::OnOff,
        ASKED,
    ),
    setting(
        "ask_change_words",
        &["safety", "ask", "change_words"],
        Usual::On,
        Takes::OnOff,
        ASKED,
    ),
];

fn of_policies(core: &AppConfig, says: fn(&PolicyConfig) -> Option<bool>) -> Value {
    json!(core.session.policy.as_ref().and_then(says))
}

/// The parts of the configuration that the shells read.
pub const SHELLS_ALONE: [&str; 4] = ["voice", "phone", "appearance", "safety"];

/// What the shells read in them beside the settings, which no page changes: whatever is under such a
/// name is theirs to check.
const BY_HAND: [&str; 13] = [
    "voice.engine",
    "voice.language",
    "voice.languages",
    "voice.words",
    "voice.invented",
    "voice.openai",
    "voice.local",
    "voice.whisper",
    "voice.live.speak",
    "phone.port",
    "appearance.avatar_figure_yes",
    "safety.ask_first",
    "safety.password_managers",
];

/// Where something stands in them that a shell reads, with dots between the names.
pub fn read_by_shells() -> impl Iterator<Item = String> {
    let pages = ALL.iter().map(|one| one.path);
    let pages = pages.filter(|path| SHELLS_ALONE.contains(&path[0]));
    pages
        .map(|path| path.join("."))
        .chain(BY_HAND.map(String::from))
}

const ITEMS: [&str; 9] = [
    "type",
    "talk",
    "live",
    "persistent",
    "menu",
    "stop",
    "settings",
    "history",
    "card",
];

fn at<'a>(root: &'a Value, path: &[&str]) -> &'a Value {
    path.iter().fold(root, |value, name| &value[*name])
}

impl Setting {
    /// What counts while the file does not say, as the file would say it.
    fn usual(&self) -> Value {
        match &self.usual {
            Usual::Core(says) => says(&CORE),
            Usual::Off => json!(false),
            Usual::On => json!(true),
            Usual::First => match &self.takes {
                Takes::OneOf(names) => json!(names[0]),
                _ => Value::Null,
            },
            Usual::None => Value::Null,
            Usual::Nobody => json!([]),
            Usual::Bubbles => json!(["talk", "live", "persistent", "menu"]),
        }
    }

    /// The page's value from the file's.
    fn read(&self, root: &Value) -> Value {
        let said = self.shown(at(root, self.path));
        said.or_else(|| self.shown(&self.usual()))
            .unwrap_or_default()
    }

    /// The page's value from one as the file has it; none for one that is not of this kind.
    fn shown(&self, value: &Value) -> Option<Value> {
        match &self.takes {
            Takes::OnOff => value.as_bool().map(Value::from),
            Takes::Number(number) => value.as_f64().map(|value| plain(value / number.per)),
            Takes::OneOf(names) => {
                let named = value.as_str().filter(|value| names.contains(value));
                named.map(Value::from)
            }
            Takes::Apps => value.is_array().then(|| value.clone()),
            Takes::Agreed => value.is_array().then(|| json!(agreed(value))),
            Takes::Size => size(value),
            Takes::CliAgents => {
                let all = value.as_array()?.iter();
                Some(all.filter_map(cli_agent).map(Value::Object).collect())
            }
            Takes::Bubbles => bubbles(value).then(|| value.clone()),
            Takes::Display | Takes::Language => value.as_str().map(Value::from),
            Takes::Character => Some(value.clone()),
        }
    }

    /// What the user is told of a value it does not take.
    fn wrong(&self, system: System) -> &'static str {
        match (&self.takes, system) {
            (Takes::Apps, System::Mac) => "set.bundles",
            (Takes::Character, System::Mac) => "set.avatar_folder",
            _ => self.wrong,
        }
    }

    fn write(&self, value: &Value, system: System, sheet: &mut Sheet) -> Result<(), Refused> {
        let wrong = || Refused::invalid(say!(self.wrong(system)));
        let written = match &self.takes {
            Takes::OnOff => value.is_boolean().then(|| value.clone()),
            Takes::Number(number) => value.as_f64().and_then(|value| {
                let fits = (number.least..=number.most).contains(&value)
                    && (!number.whole || value.fract() == 0.0);
                // What the file has in other units is a whole number there.
                let value = match number.per {
                    1.0 => value,
                    per => (value * per).round(),
                };
                fits.then(|| plain(value))
            }),
            Takes::OneOf(names) => {
                let named = value.as_str().filter(|value| names.contains(value));
                named.map(Value::from)
            }
            Takes::Apps | Takes::Agreed => {
                let is_id = |id: &Value| id.as_str().is_some_and(|id| !id.is_empty());
                let all = value.as_array().filter(|ids| ids.iter().all(is_id));
                all.map(|_| value.clone())
            }
            Takes::Display => {
                let named = value.as_str().is_some_and(|name| !name.is_empty());
                let named = (value.is_null() || named).then(|| value.clone());
                // What the user wrote there by hand goes before the name.
                if named.is_some() && captures_by_hand(&sheet.root) {
                    let gone = sheet.put(&["session", "capture", "target"], &Value::Null);
                    gone.map_err(Refused::failed)?;
                }
                named
            }
            Takes::Size => size(value),
            Takes::CliAgents => Some(cli_agents(value).ok_or_else(wrong)??),
            Takes::Language => {
                let has = |name| ra_words::languages().any(|one| one == name);
                let known = value.is_null() || value.as_str().is_some_and(has);
                known.then(|| value.clone())
            }
            // None of the user's own: the app's.
            Takes::Bubbles => (value.is_null() || bubbles(value)).then(|| value.clone()),
            Takes::Character => {
                // What is in the folder is the shell's to look at, before it asks this.
                let folder = || value.as_str().is_some_and(|path| path.starts_with('/'));
                let known = value.is_null() || value == "bolt";
                (known || system == System::Mac && folder()).then(|| value.clone())
            }
        };
        let written = written.ok_or_else(wrong)?;
        // Two of one name: no session would start.
        let (agents, on) = match self.name {
            "browser" => (
                at(&sheet.root, &["session", "cli_agents", "agents"]),
                written == true,
            ),
            "cli_agents" => (
                &written,
                *at(&sheet.root, &["session", "browser", "on"]) == true,
            ),
            _ => (&Value::Null, false),
        };
        let is_browser = |agent: &Value| {
            let name = agent["name"].as_str().unwrap_or_default();
            name.eq_ignore_ascii_case("browser")
        };
        if on && agents.as_array().into_iter().flatten().any(is_browser) {
            return Err(Refused::invalid(say!("cli.is_browser")));
        }
        if self.path.starts_with(POLICY) && !sheet.root["session"]["policy"].is_object() {
            // A section that does not say so is on.
            let on = sheet.put(&[POLICY, &["on"]].concat(), &json!(false));
            on.map_err(Refused::failed)?;
        }
        sheet.put(self.path, &written).map_err(Refused::failed)
    }
}

/// Whether the file says itself what is captured, as no page does.
pub fn captures_by_hand(root: &Value) -> bool {
    !at(root, &["session", "capture", "target"]).is_null()
}

/// Without the ".0" of a number that is whole.
fn plain(value: f64) -> Value {
    match value.fract() == 0.0 && value.abs() < 1e15 {
        true => json!(value as i64),
        false => json!(value),
    }
}

/// Each side as the core takes it.
fn size(value: &Value) -> Option<Value> {
    let [w, h] = value.as_array()?.as_slice() else {
        return None;
    };
    let side = |side: &Value| {
        let side = side.as_f64().filter(|side| side.fract() == 0.0)?;
        (320.0..=1568.0).contains(&side).then_some(side as u32)
    };
    Some(json!([side(w)?, side(h)?]))
}

fn bubbles(value: &Value) -> bool {
    let Some(all) = value.as_array().filter(|all| all.len() <= 4) else {
        return false;
    };
    let mut names = BTreeSet::new();
    let has = |item: &Value, name: &str| {
        item[name]
            .as_str()
            .is_some_and(|text| !text.trim().is_empty())
    };
    all.iter().all(|item| match item.as_str() {
        Some(name) => ITEMS.contains(&name) && names.insert(name),
        None => has(item, "label") && has(item, "task"),
    })
}

/// What a command-line agent has, each a text. The page has a field for the first two; the others are
/// said in the file.
const CLI_AGENT: [&str; 6] = ["name", "command", "kind", "folder", "mode", "about"];

/// One without what is empty; none where a value is not of the form.
fn cli_agent(agent: &Value) -> Option<Map<String, Value>> {
    let mut fields = Map::new();
    for name in CLI_AGENT {
        match &agent[name] {
            Value::Null => {}
            Value::String(text) if text.trim().is_empty() => {}
            Value::String(text) => drop(fields.insert(name.into(), text.trim().into())),
            _ => return None,
        }
    }
    Some(fields)
}

/// The command-line agents of the page, by the core's rules for them; none where a value is not
/// even of the form.
fn cli_agents(value: &Value) -> Option<Result<Value, Refused>> {
    let mut names = BTreeSet::new();
    let mut all = Vec::new();
    for row in value.as_array()? {
        let fields = cli_agent(row)?;
        let of = |field: &str| fields.get(field).and_then(Value::as_str);
        let name = of("name").unwrap_or_default();
        let wrong = match () {
            () if name.is_empty() => Some(say!("cli.no_name")),
            () if name.contains([':', '：', '\n']) || name.parse::<u64>().is_ok() => {
                Some(say!("cli.bad_name", name = name))
            }
            () if !names.insert(name.to_lowercase()) => Some(say!("cli.twice", name = name)),
            () if of("command").is_none() => Some(say!("cli.no_command", name = name)),
            () => None,
        };
        if let Some(wrong) = wrong {
            return Some(Err(Refused::invalid(wrong)));
        }
        all.push(Value::Object(fields));
    }
    Some(Ok(Value::Array(all)))
}

/// Who may hear the user and see the screen in Live, by the ids the library gives them.
pub fn agreed(value: &Value) -> Vec<String> {
    let all = value.as_array().into_iter().flatten();
    all.filter_map(Value::as_str).map(str::to_owned).collect()
}

/// Every setting's value for the page.
pub fn values(root: &Value) -> Value {
    let all = ALL.iter().map(|one| (one.name.to_string(), one.read(root)));
    Value::Object(all.collect())
}

/// Puts what counts into the parts of a configuration that only a shell reads, wherever they do not
/// say: one that reads them itself, in another language, needs no defaults of its own.
pub fn fill(config: &mut Value) {
    let missing = |one: &&Setting| {
        let is_shells = SHELLS_ALONE.contains(&one.path[0]);
        is_shells && at(config, one.path).is_null()
    };
    for one in ALL.iter().filter(missing).collect::<Vec<_>>() {
        let (name, folders) = one.path.split_last().expect("a setting has a name");
        let mut part = &mut *config;
        for folder in folders {
            if !part[*folder].is_object() {
                part[*folder] = Map::new().into();
            }
            part = &mut part[*folder];
        }
        part[*name] = one.usual();
    }
}

/// Writes a setting's value, or with none given its default: what the app's first configuration,
/// `first`, says, or else the usual one.
pub fn write(
    name: &str,
    value: Option<&Value>,
    first: &Value,
    system: System,
    sheet: &mut Sheet,
) -> Result<(), Refused> {
    if name == "pre_authorized" {
        return Err(Refused::invalid(say!("set.pre_authorized")));
    }
    let setting = ALL.iter().find(|one| one.name == name);
    let setting =
        setting.ok_or_else(|| Refused::invalid(format!("There is no setting called {name}.")))?;
    match (value, &setting.takes) {
        (Some(value), _) => setting.write(value, system, sheet),
        // None of the user's own then, and not the app's four written out.
        (None, Takes::Bubbles) => setting.write(&Value::Null, system, sheet),
        (None, _) => setting.write(&setting.read(first), system, sheet),
    }
}

/// The settings a session that runs follows at once.
pub const AT_ONCE: [&str; 8] = [
    "language",
    "mcp",
    "terminal_answers",
    "persistent",
    "live_consent",
    "phone",
    "phone_keep_awake",
    "look_for_updates",
];
