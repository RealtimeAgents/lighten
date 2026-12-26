//! The user's configuration as one file, for another computer of theirs: what is in `config/` of the
//! app's folder ([`ra_protocol::app_files`]), and no key. A file that came is looked at first: it is taken apart
//! into a folder that is made as the app's own is, so that all that reads that one reads it too. It takes the place
//! of the user's own with their yes alone, and what it replaces is kept.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ra_core::classes::files::{PYTHON, names};
use ra_model::{Account, Address, Provider};
use ra_protocol::app_files::{AppFile, Part};
use ra_settings::AppConfig;
use ra_words::say;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

use crate::bridge::{Answer, Refused};
use crate::config::Folder;
use crate::sheet::Sheet;

/// The file that says whose the others are.
const SAYS: &str = "lighten.json";
/// How they are laid out. One of a later version may be laid out as this one does not know.
const LAID_OUT: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Says {
    configuration_of_lighten: u32,
}

/// Where a configuration may name another place than the app's for what goes along.
const ELSEWHERE: [(AppFile, &[&str]); 3] = [
    (AppFile::Teams, &["session", "team", "folder"]),
    (AppFile::Tools, &["session", "policy", "folder"]),
    (AppFile::Memory, &["session", "memory", "file"]),
];
/// What else it may name by a path: with the path of one computer it says nothing on another.
const BY_PATH: [&[&str]; 6] = [
    &["session", "team", "python", "command"],
    &["session", "policy", "instructions"],
    &["session", "browser", "program"],
    &["session", "browser", "profile"],
    &["session", "browser", "downloads"],
    &["appearance", "avatar_model"],
];
/// What protects this computer, opens a door to it, starts a program on it or says yes for its user. A file
/// that came decides none of it, for it may be anybody's: it stays as it is here.
const STAYS: [&[&str]; 21] = [
    &["safety"],
    &["gate"],
    &["mcp"],
    &["terminal_answers"],
    &["phone"],
    &["secrets"],
    &["records_dir"],
    &["voice", "live", "consent"],
    &["session", "budget_usd"],
    &["session", "budget_for"],
    &["session", "persistent_pause_s"],
    &["session", "confirm_timeout_ms"],
    &["session", "cli_agents"],
    &["session", "browser", "program"],
    &["session", "browser", "arguments"],
    &["session", "browser", "profile"],
    // A file in the folder of what starts with the computer would be started.
    &["session", "browser", "downloads"],
    &["session", "policy", "helper"],
    &["session", "policy", "instructions"],
    &["session", "team", "python"],
    &["appearance", "avatar_figure_yes"],
];
/// What comes along though it is inside one that stays: it is about how the app works.
const COMES: [&[&str]; 2] = [&["gate", "act_in_background"], &["gate", "borrow_pointer"]];
/// Lists that protect the more, the longer they are: what is on either goes on.
const JOINED: [&[&str]; 2] = [
    &["session", "capture", "excluded_apps"],
    &["session", "memory", "never"],
];

fn failed(why: impl ToString) -> Refused {
    Refused::failed(why.to_string())
}

fn at<'a>(root: &'a Value, path: &[&str]) -> &'a Value {
    path.iter().fold(root, |value, name| &value[*name])
}

fn is_path(value: &Value) -> bool {
    value.as_str().is_some_and(|it| Path::new(it).is_absolute())
}

/// The files in `place`, or itself where it is one, each by the name it has in the export. What is still being
/// written and what the system keeps for itself stay.
fn collect(place: &Path, name: &str, files: &mut BTreeMap<String, PathBuf>) {
    if place.is_file() {
        files.insert(name.into(), place.into());
    }
    for entry in std::fs::read_dir(place).into_iter().flatten().flatten() {
        let own = entry.file_name().to_string_lossy().into_owned();
        if !own.starts_with('.') && !own.ends_with(".new") {
            collect(&entry.path(), &format!("{name}/{own}"), files);
        }
    }
}

/// Writes the file, and says where it is. The one before is gone.
pub fn export(folder: &Folder) -> Result<PathBuf, Refused> {
    let mut sheet = Sheet::read(folder.text().map_err(failed)?).map_err(failed)?;
    let config = Part::Config.name();
    let named = |place: AppFile| format!("{config}/{}", place.name());
    let mut files = BTreeMap::new();
    collect(&Part::Config.within(&folder.0), config, &mut files);
    for (place, path) in ELSEWHERE {
        let Some(there) = at(&sheet.root, path).as_str().map(PathBuf::from) else {
            continue;
        };
        let inside = format!("{}/", named(place));
        files.retain(|name, _| *name != named(place) && !name.starts_with(&inside));
        collect(&there, &named(place), &mut files);
        sheet.take(path).map_err(failed)?;
    }
    for path in BY_PATH {
        if is_path(at(&sheet.root, path)) {
            sheet.take(path).map_err(failed)?;
        }
    }
    if is_path(&sheet.root["records_dir"]) {
        let usual = json!(AppFile::Records.name());
        sheet.put(&["records_dir"], &usual).map_err(failed)?;
    }

    let says = json!(Says {
        configuration_of_lighten: LAID_OUT
    });
    let mut whole = ZipWriter::new(Cursor::new(Vec::new()));
    let mut add = |name: &str, bytes: &[u8]| -> Result<(), Refused> {
        whole
            .start_file(name, SimpleFileOptions::default())
            .map_err(failed)?;
        whole.write_all(bytes).map_err(failed)
    };
    add(SAYS, says.to_string().as_bytes())?;
    for (name, file) in files {
        if name == named(AppFile::Config) {
            add(&name, sheet.text().as_bytes())?;
        } else {
            let bytes = std::fs::read(&file);
            let bytes = bytes.map_err(|why| failed(format!("{}: {why}", file.display())))?;
            add(&name, &bytes)?;
        }
    }
    let whole = whole.finish().map_err(failed)?.into_inner();
    let place = folder.at(AppFile::Exported);
    clear(&place)?;
    let day = jiff::ZonedDateTime::now().strftime("%Y-%m-%d");
    let file = place.join(format!("Lighten {day}.zip"));
    std::fs::write(&file, whole).map_err(failed)?;
    Ok(file)
}

/// An empty folder there.
fn clear(place: &Path) -> Result<(), Refused> {
    if place.exists() {
        std::fs::remove_dir_all(place).map_err(failed)?;
    }
    std::fs::create_dir_all(place).map_err(failed)
}

/// Takes the file apart, which came as text in base 64, and says what is in it. Nothing of the user's own
/// changes. `is_kept`: whether a key is kept here under this name.
pub fn look(folder: &Folder, file: &str, is_kept: impl Fn(&str) -> bool) -> Answer {
    let looked = Folder(folder.at(AppFile::Looked));
    clear(&looked.0)?;
    let here = folder.read().map_err(failed)?;
    // Of one that is refused nothing is left that could be imported.
    take_apart(&looked, file, |sheet| made_safe(sheet, &here, is_kept))
        .inspect_err(|_| drop(std::fs::remove_dir_all(&looked.0)))
}

/// Makes `sheet`, a configuration that came, one that may take the place of the user's own, `here`: nothing in
/// it opens this computer to anybody, and no key and no sign-in goes to another server than now. Says which
/// servers it has models at that are neither those of the app's accounts nor in use here.
fn made_safe(
    sheet: &mut Sheet,
    here: &Value,
    is_kept: impl Fn(&str) -> bool,
) -> Result<BTreeSet<String>, String> {
    let came = &sheet.root;
    let comes = COMES.map(|path| (path, at(came, path).clone()));
    let joined = JOINED.map(|path| {
        let mut all: Vec<Value> = Vec::new();
        for one in [here, came]
            .into_iter()
            .flat_map(|of| at(of, path).as_array())
            .flatten()
        {
            if !all.contains(one) {
                all.push(one.clone());
            }
        }
        (
            path,
            if all.is_empty() {
                Value::Null
            } else {
                json!(all)
            },
        )
    });
    let stays = STAYS.map(|path| (path, at(here, path).clone()));
    // What goes along with it came with it.
    let elsewhere = ELSEWHERE.map(|(_, path)| (path, Value::Null));
    let theirs = BY_PATH.iter().filter(|path| is_path(at(came, path)));
    let theirs: Vec<_> = theirs.map(|path| (*path, Value::Null)).collect();
    let all = theirs.into_iter().chain(elsewhere).chain(stays);
    for (path, value) in all.chain(comes).chain(joined) {
        match value {
            Value::Null => sheet.take(path)?,
            value => sheet.put(path, &value)?,
        }
    }

    let mut servers = BTreeSet::new();
    for path in [MODELS, VOICE] {
        let mut value = at(&sheet.root, path).clone();
        match &mut value {
            Value::Array(models) => {
                for model in models {
                    servers.extend(sends_to(model, here, &is_kept));
                }
            }
            voice => servers.extend(sends_to(voice, here, &is_kept)),
        }
        if at(&sheet.root, path) != &value {
            sheet.put(path, &value)?;
        }
    }
    Ok(servers)
}

/// All that a configuration has at a server: its models, and the one that writes down what is said.
const MODELS: &[&str] = &["models"];
const VOICE: &[&str] = &["voice", "openai"];

/// Takes the key out of `one`, a model that came, where it is none for its server, and says which server that
/// is when the user has to be told.
fn sends_to(one: &mut Value, here: &Value, is_kept: impl Fn(&str) -> bool) -> Option<String> {
    let of = |one: &Value| ["provider", "base_url", "api_key_env"].map(|name| one[name].clone());
    let own = || {
        let models = at(here, MODELS).as_array().into_iter().flatten();
        models.chain([at(here, VOICE)])
    };
    if own().any(|own| of(own) == of(one)) {
        return None;
    }
    let address = one["base_url"].as_str()?.to_owned();
    let there = Address::read(&address)?;
    let is_there = |own: &Value| {
        let own = own["base_url"].as_str().and_then(Address::read);
        own.is_some_and(|own| own.same_server(&there))
    };
    let accounts = Account::all();

    // Who signs in there signs in nowhere else.
    let signs_in = accounts.iter().find(|account| {
        let speaks = |provider: &Provider| json!(provider) == one["provider"];
        account.key.is_none() && account.providers.iter().any(speaks)
    });
    if let Some(account) = signs_in.filter(|account| !account.is_at(&address)) {
        one["base_url"] = json!(account.base_url);
        return None;
    }
    // A key goes to the account whose it is, or where it goes already.
    if let Some(key) = one["api_key_env"].as_str() {
        let whose = accounts
            .iter()
            .find(|account| account.key.as_deref() == Some(key));
        let mut used = own().filter(|own| own["api_key_env"] == key).peekable();
        let is_the_users = whose.is_some() || used.peek().is_some() || is_kept(key);
        let goes = whose.is_some_and(|account| account.is_at(&address)) || used.any(is_there);
        if is_the_users && !goes {
            one["api_key_env"] = Value::Null;
        }
    }
    let known = accounts.iter().any(|account| account.is_at(&address));
    (!known && !there.is_here() && !own().any(is_there)).then(|| there.server())
}

fn take_apart(
    looked: &Folder,
    file: &str,
    made_safe: impl FnOnce(&mut Sheet) -> Result<BTreeSet<String>, String>,
) -> Answer {
    let not_ours = || Refused::invalid(say!("carried.not_ours"));
    let file = STANDARD.decode(file).map_err(|_| not_ours())?;
    let mut whole = ZipArchive::new(Cursor::new(file)).map_err(|_| not_ours())?;
    let mut files = BTreeMap::new();
    for at in 0..whole.len() {
        let mut one = whole.by_index(at).map_err(|_| not_ours())?;
        let mut bytes = Vec::new();
        one.read_to_end(&mut bytes).map_err(|_| not_ours())?;
        // None for a name that leads out of the folder it is taken apart in.
        if let Some(name) = one.enclosed_name().filter(|_| one.is_file()) {
            files.insert(name, bytes);
        }
    }
    let says = files.get(Path::new(SAYS)).ok_or_else(not_ours)?;
    let Says {
        configuration_of_lighten: laid_out,
    } = serde_json::from_slice(says).map_err(|_| not_ours())?;
    if laid_out > LAID_OUT {
        return Err(Refused::invalid(say!("carried.newer")));
    }

    let ours = |name: &Path| name.starts_with(Part::Config.name());
    for (name, bytes) in files.iter().filter(|(name, _)| ours(name)) {
        let file = looked.0.join(name);
        let made = std::fs::create_dir_all(file.parent().expect("it is in a folder"));
        made.and_then(|()| std::fs::write(&file, bytes))
            .map_err(failed)?;
    }
    if !looked.config().exists() {
        return Err(not_ours());
    }
    let does_not_read = |why: String| Refused::invalid(say!("carried.does_not_read", why = why));
    // It has to read before it is changed too: what is wrong with it is said in its own words.
    let reads = || AppConfig::of(looked.read()?, &looked.config()).map(drop);
    reads().map_err(does_not_read)?;
    let servers = looked.change(|sheet| made_safe(sheet).map_err(failed))?;
    reads().map_err(does_not_read)?;

    let kept = looked.ask("kept.list", json!({})).map_err(failed)?;
    let memory = looked.ask("memory.list", json!({})).map_err(failed)?;
    let many = |all: &Value| all.as_array().map_or(0, Vec::len);
    let teams = names(&looked.at(AppFile::Teams));
    let mut python = std::fs::read_dir(looked.at(AppFile::Teams))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.ends_with(PYTHON))
        .collect::<Vec<_>>();
    python.sort();
    Ok(json!({
        "teams": teams.len(), "python": python,
        "policies": many(&kept["policies"]), "tools": many(&kept["tools"]),
        "memories": many(&memory["memories"]), "servers": servers,
    }))
}

/// Puts what was looked at last in the place of the user's configuration.
pub fn import(folder: &Folder) -> Answer {
    let looked = Folder(folder.at(AppFile::Looked));
    if !looked.config().exists() {
        return Err(Refused::invalid("No file was looked at."));
    }
    let now = jiff::ZonedDateTime::now().strftime("%Y-%m-%d %H.%M.%S");
    let before = folder.at(AppFile::Before).join(now.to_string());
    folder
        .replace(&Part::Config.within(&looked.0), &before)
        .map_err(failed)?;
    std::fs::remove_dir_all(&looked.0).map_err(failed)?;
    Ok(json!({}))
}
