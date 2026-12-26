//! The settings' and the setup's pages for a shell in another language: the C side of
//! [`ra_shell::pages::Pages`], which answers them on every system. One function answers all. The app
//! itself asks it the few things that it cannot know otherwise ([`own`];
//! docs/code/bridge.md, "Asked by the app itself").

use std::ffi::{CString, c_char, c_void};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use ra_core::past;
use ra_embed::ffi::{border, bytes, c_string};
use ra_protocol::HotkeyName;
use ra_protocol::app_files::AppFile;
use ra_settings::AppConfig;
use ra_shell::accounts;
use ra_shell::bridge::{Answer, Refused, Request};
use ra_shell::config::{Folder, Keys, SignInAmongKeys, fill_keys};
use ra_shell::examples::Examples;
use ra_shell::keyboard::System;
use ra_shell::pages::{Pages, Talks, told};
use ra_shell::settings;
use ra_shell::sign_in::{check_key, test_model};
use ra_shell::storage::Hears;
use ra_shell::update::{Releases, Updates};
use ra_words::say;
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// What the header calls `ra_text_fn`.
pub type RaTextFn = extern "C" fn(out: *mut c_void, text: *const u8, len: usize);
type Named = extern "C" fn(
    context: *mut c_void,
    name: *const c_char,
    out: *mut c_void,
    say: RaTextFn,
) -> bool;

/// What the header calls `ra_key_store`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RaKeyStore {
    pub context: *mut c_void,
    pub has: Named,
    pub load: Named,
    pub save: extern "C" fn(
        context: *mut c_void,
        name: *const c_char,
        value: *const u8,
        len: usize,
        out: *mut c_void,
        say: RaTextFn,
    ) -> bool,
    pub remove: Named,
}

// The header says it is called from any thread, so the shell has made it safe for that.
unsafe impl Send for RaKeyStore {}
unsafe impl Sync for RaKeyStore {}

impl RaKeyStore {
    /// What the shell said of the key called `name`, or why it could not do as it was asked.
    fn ask(
        &self,
        name: &str,
        ask: impl FnOnce(*const c_char, *mut c_void, RaTextFn) -> bool,
    ) -> Result<Option<String>, String> {
        extern "C" fn say(out: *mut c_void, text: *const u8, len: usize) {
            // SAFETY: `out` is the `Option` below, alive for the whole call, and the shell promises
            // that `text` is valid for `len` bytes during this one.
            let (out, text) = unsafe { (&mut *out.cast::<Option<String>>(), bytes(text, len)) };
            *out = Some(String::from_utf8_lossy(text).into_owned());
        }
        let name = CString::new(name).map_err(|error| error.to_string())?;
        let mut said: Option<String> = None;
        match ask(name.as_ptr(), (&raw mut said).cast(), say) {
            true => Ok(said),
            false => Err(said.unwrap_or_default()),
        }
    }

    fn has(&self, name: &str) -> Result<bool, String> {
        let there = self.ask(name, |name, out, say| {
            (self.has)(self.context, name, out, say)
        });
        Ok(there?.is_some())
    }

    fn load(&self, name: &str) -> Result<Option<String>, String> {
        self.ask(name, |name, out, say| {
            (self.load)(self.context, name, out, say)
        })
    }

    fn save(&self, name: &str, value: &str) -> Result<(), String> {
        let kept = self.ask(name, |name, out, say| {
            (self.save)(self.context, name, value.as_ptr(), value.len(), out, say)
        });
        kept.map(drop)
    }

    fn remove(&self, name: &str) -> Result<(), String> {
        let gone = self.ask(name, |name, out, say| {
            (self.remove)(self.context, name, out, say)
        });
        gone.map(drop)
    }
}

struct Kept {
    store: RaKeyStore,
    folder: Folder,
}

impl Keys for Kept {
    fn place(&self) -> String {
        let file = self.file().map(|file| file.display().to_string());
        file.unwrap_or_else(|| say!("place.keychain").shown())
    }
    fn file(&self) -> Option<PathBuf> {
        (secrets(&self.folder) == "file").then(|| self.folder.at(AppFile::Secrets))
    }
    fn find(&self, name: &str) -> Result<Option<String>, String> {
        self.store.load(name)
    }
    fn has(&self, name: &str) -> Result<bool, String> {
        self.store.has(name)
    }
    fn save(&self, name: &str, value: &str) -> Result<(), String> {
        self.store.save(name, value)
    }
    fn delete(&self, name: &str) -> Result<(), String> {
        self.store.remove(name)
    }
}

/// Where the user has the keys kept, as the configuration says: `keychain` unless it says another
/// place, which the shell knows or refuses.
fn secrets(folder: &Folder) -> Value {
    match folder.read_if_there()["secrets"].take() {
        Value::Null => json!("keychain"),
        place => place,
    }
}

/// What does not change while the app runs, as the header says it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Facts {
    system: System,
    version: String,
    folder: PathBuf,
    sign_in: String,
    examples: PathBuf,
    /// Each with its keys where the file names none, or without.
    hotkeys: Vec<(HotkeyName, Option<String>)>,
    hears: Hears,
}

/// What the header calls `ra_pages`.
pub struct RaPages {
    pages: Pages,
    updates: Updates,
}

/// # Safety
/// As the header says: `json` is valid for `len` bytes, and `keys` points to a store that is good for
/// as long as the program runs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_pages_new(
    json: *const u8,
    len: usize,
    keys: *const RaKeyStore,
) -> *mut RaPages {
    let made = || {
        // SAFETY: the caller's promise.
        let (json, store) = unsafe { (bytes(json, len), *keys) };
        let facts: Facts = serde_json::from_slice(json).ok()?;
        let hotkeys = facts.hotkeys.into_iter();
        let hotkeys = hotkeys.map(|(name, keys)| (name, keys.map(|keys| &*keys.leak())));
        let folder = Folder(facts.folder);
        let keys = Arc::new(Kept {
            store,
            folder: folder.clone(),
        });
        let sign_in = Arc::new(SignInAmongKeys {
            keys: keys.clone(),
            // For as long as the program runs, as the hot keys below.
            name: facts.sign_in.leak(),
        });
        // Which models the plan gives is known by it too.
        ra_settings::use_sign_in(sign_in.clone());
        let updates = Updates::new(Releases::known(), &facts.version, folder.clone());
        let pages = Pages {
            system: facts.system,
            keys,
            folder,
            sign_in,
            // As the ones that a system has in its code.
            hotkeys: hotkeys.collect::<Vec<_>>().leak(),
            // Whose records are being written now is seen by the files.
            written: Mutex::default(),
            examples: Examples(facts.examples),
            // Which there are is the shell's to add.
            displays: Vec::new,
            hears: facts.hears,
        };
        Some(Box::into_raw(Box::new(RaPages { pages, updates })))
    };
    border(|_| None, made).unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// `pages` came from [`ra_pages_new`] and was not freed; `request` is valid for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_pages_answer(
    pages: *const RaPages,
    request: *const u8,
    len: usize,
) -> *mut c_char {
    let answer = border(
        |why| refused(Refused::failed(why)),
        || {
            // SAFETY: the caller's promise.
            let (pages, request) = unsafe { (&*pages, bytes(request, len)) };
            answer(pages, request)
        },
    );
    c_string(&answer.to_string())
}

/// # Safety
/// `pages` came from [`ra_pages_new`] and is not used after this call, or is null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_pages_free(pages: *mut RaPages) {
    border(drop, || {
        if !pages.is_null() {
            // SAFETY: the caller's promise.
            drop(unsafe { Box::from_raw(pages) });
        }
    });
}

fn refused(Refused { code, message }: Refused) -> Value {
    json!({"error": {"code": code, "message": message.shown(), "words": message.by_key()}})
}

/// `{"method", "params"}`, as a page sends it; its number is the shell's.
#[derive(Deserialize)]
struct Asked {
    method: String,
    #[serde(default)]
    params: Map<String, Value>,
}

fn answer(all: &RaPages, request: &[u8]) -> Value {
    let request = match serde_json::from_slice(request) {
        Ok(Asked { method, params }) => Request {
            id: 0,
            method,
            params,
        },
        Err(error) => return refused(Refused::invalid(error.to_string())),
    };
    said(all, &request).unwrap_or_else(refused)
}

/// The whole answer, as the header says it.
fn said(all: &RaPages, request: &Request) -> Result<Value, Refused> {
    let pages = &all.pages;
    let shells = |name: &str, what: Value| Ok(json!({"shell": true, name: what}));
    let answer = match request.method.as_str() {
        "files.reveal" => return shells("path", json!(pages.reveals(request)?)),
        "history.give" => return shells("path", json!(pages.given(request)?)),
        "history.export" => return shells("path", json!(pages.table(request)?)),
        "configuration.export" => return shells("path", json!(pages.exported()?)),
        "keys.openPage" => {
            let provider = request.text("provider").unwrap_or_default();
            let page = accounts::key_pages()[provider].take();
            match page.is_null() {
                true => Err(Refused::invalid(say!("page.no_key_page"))),
                false => return shells("page", page),
            }
        }
        "model.test" => test_model(pages, request),
        "keys.check" => check_key(pages, request),
        "browser.open" => {
            let address = request.text("address").unwrap_or_default();
            let config = pages.folder.read().map_err(Refused::failed)?;
            let config = AppConfig::of(config, &pages.folder.config()).map_err(Refused::failed)?;
            let opened = ra_browser::job::sign_in(&config.session.browser, address);
            opened.map(|()| json!({})).map_err(Refused::failed)
        }
        // Without it the shell says which browser the system opens pages with.
        "browser.name" => match ra_browser::find::usual() {
            Some(name) => Ok(json!({"name": name})),
            None => return Ok(json!({"shell": true})),
        },
        "setup.finish" => pages.finish_setup(),
        _ => {
            let answer = pages.answer(request).or_else(|| own(pages, request));
            match answer.or_else(|| update(&all.updates, request)) {
                Some(answer) => answer,
                None => return Ok(json!({"shell": true})),
            }
        }
    };
    let mut said = json!({"result": answer?});
    if Pages::changes_session(request) {
        said["next_session"] = json!(true);
    }
    Ok(said)
}

/// What the app asks for itself.
fn own(pages: &Pages, request: &Request) -> Option<Answer> {
    Some(match request.method.as_str() {
        "app.state" => Ok(json!({
            "language": pages.folder.read_if_there()["appearance"]["language"],
            "secrets": secrets(&pages.folder),
            "opens_setup": pages.opens_setup(),
        })),
        "app.config" => config(pages, request.params.get("keys") == Some(&json!(true))),
        "app.session" => session(pages),
        "app.begin_setup" => pages.begin_setup(),
        "app.add_live" => pages.add_live().map(|()| json!({})),
        "app.run_records" => run_records(request.text("file").unwrap_or_default()),
        _ => return None,
    })
}

/// What the app asks for itself of a newer version. Whether it can put one in place is its own to say,
/// so the pages' `update.*` are too.
fn update(updates: &Updates, request: &Request) -> Option<Answer> {
    let stands = || {
        let update = updates.update().map(
            |update| json!({"version": update.version, "page": update.page, "size": update.size()}),
        );
        let came = updates.came();
        let came = came.map(|came| json!({"done": came.done, "total": came.total}));
        json!({"update": update, "came": came})
    };
    Some(match request.method.as_str() {
        "app.update" => {
            let busy = request.params.get("busy") == Some(&json!(true));
            updates.tick(SystemTime::now(), busy);
            Ok(stands())
        }
        "app.look_for_update" => updates.look().map(|()| stands()).map_err(Refused::failed),
        "app.download_update" => (updates.download())
            .map(|(file, version)| json!({"file": file, "version": version}))
            .map_err(Refused::failed),
        _ => return None,
    })
}

/// What the records in `file`, a session's that had one task to do, say for the report of it.
fn run_records(file: &str) -> Answer {
    let text = std::fs::read_to_string(file).map_err(|why| Refused::failed(why.to_string()))?;
    let run = past::run(&text);
    let agents = run.agents.map(|agents| {
        let told = agents.into_iter().map(|agent| {
            json!({
                "name": agent.name, "model": agent.model.or(agent.title), "ms": agent.ms,
                "requests": agent.requests, "cost_usd": agent.cost_usd,
            })
        });
        told.collect::<Vec<_>>()
    });
    let pause = run.time.as_ref().and_then(|time| time.longest_pause);
    let pause = pause.map(|it| json!({"part": it.part, "ms": it.ms, "ms_after_start": it.from_ms}));
    Ok(json!({
        "task": run.text, "done": run.done, "actions": run.actions,
        "ms_by_part": run.time.map(|time| time.ms_by_part), "longest_pause": pause,
        "agents": agents,
    }))
}

/// The configuration as it is now, for the parts of the app that read it themselves.
fn config(pages: &Pages, keys: bool) -> Answer {
    let mut config = pages.folder.read().map_err(Refused::failed)?;
    if keys {
        fill_keys(&config, &*pages.keys).map_err(Refused::failed)?;
    }
    settings::fill(&mut config);
    Ok(json!({"config": config.to_string(), "settings": settings::values(&config)}))
}

/// All that a session needs to start now: with the keys that are kept, which say who can talk in Live,
/// in the program's environment.
fn session(pages: &Pages) -> Answer {
    let mut config = pages.folder.read().map_err(Refused::failed)?;
    fill_keys(&config, &*pages.keys).map_err(Refused::failed)?;
    // What is wrong with the files that say how the models work together is said here.
    let agents = pages.folder.ask("team.agents", json!({}));
    let agents = agents.map_err(Refused::failed)?;
    let lacks = pages.lacks(&config)?;
    let in_use = pages.in_use(&config);
    let session = &mut config["session"];
    if !session["team"].is_null() || !session["live"].is_null() {
        // Where its files are the core cannot tell: it gets no path of the configuration.
        told(&mut session["team"])["folder"] = agents["folder"].clone();
    }
    settings::fill(&mut config);
    let unread = pages.folder.says_unread();
    let main = pages.main();
    Ok(json!({
        "config": config.to_string(), "settings": settings::values(&config),
        "hotkeys": pages.hotkeys(&config)?,
        "main": main.map(|main| main.title.unwrap_or(main.name)),
        "talks": talks(pages, pages.talks()?),
        "in_use": in_use,
        "lacks": lacks.map(|it| json!({"words": it.words.by_key(), "sign_in": it.sign_in})),
        "unread": unread.map(|words| words.by_key()),
    }))
}

fn talks(pages: &Pages, talks: Talks) -> Value {
    let key = talks.key.as_deref();
    json!({
        "model": talks.model, "has_key": key.is_none_or(|key| pages.has_key(key)),
        "who": talks.who, "sheet": talks.sheet, "voices": talks.voices,
        "idle_off_s": talks.idle_off_s, "speaks": talks.speaks,
    })
}
