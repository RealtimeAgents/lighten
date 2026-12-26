//! The executor ([`ra_shell::executor`]) for a shell in another language: which way an action is done,
//! what is asked first, how it is posted and what is reported are the library's, as on every other
//! system. The shell gives what only its system can: it is asked what lies under an action and what
//! has the keyboard, and it posts an event, presses a control or opens an app when it is told to. The
//! forms of what crosses are in `ra_embed.h`.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::Arc;

use bytes::Bytes;
use ra_core::broke::Faults;
use ra_embed::ShellEvent;
use ra_embed::ffi::{RaSession, border, bytes};
use ra_protocol::{
    Action, AllowedApps, Confirm, Element, ElementRole, Geometry, Micros, NotOn, Point, Rect,
    TypeMore, keys,
};
use ra_shell::combo::Combo;
use ra_shell::controls::{Call, Controls, Miss, Value as Holds};
use ra_shell::elements::Table;
use ra_shell::executor::{Core, Executor, Named, Opener, Opening, Post, System};
use ra_shell::keyboard;
use ra_shell::landing::{Landing, WindowAt};
use ra_shell::plan::{Held, Key, KeyMap, Mods, Step};
use ra_shell::poster::EventSink;
use ra_shell::risk::{Control, Rules, Selected, Under};
use ra_words::Wording;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// What the header calls `ra_executor_system`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RaExecutorSystem {
    pub context: *mut c_void,
    pub now_us: extern "C" fn(context: *mut c_void) -> u64,
    pub ask: extern "C" fn(context: *mut c_void, what: *const u8, len: usize, answer: *mut c_void),
}

// The header says that what is behind `context` may be asked from any thread.
unsafe impl Send for RaExecutorSystem {}
unsafe impl Sync for RaExecutorSystem {}

/// What the header calls `ra_executor`.
pub struct RaExecutor(Executor);

/// What does not change while it runs.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Parts {
    /// The keys by the names actions have for them, and the system's number of each.
    keys: HashMap<String, u16>,
    system_keys: HashSet<String>,
    never: Vec<Never>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Never {
    held: Mods,
    key: String,
    does: String,
}

/// What the shell tells it.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Said {
    /// One of the core's.
    Command(Command),
    /// What the newest frame lists, by which the actions from here on are judged.
    Controls(Option<Listed>),
    /// Where they may land.
    Landing(Where),
    /// The user said yes to the question about this action.
    Yes(String),
}

/// The commands of [`ra_embed::ShellCommand`] that are for an executor.
#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
enum Command {
    Post {
        action_id: String,
        action: Action,
        geometry: Geometry,
        background: bool,
        pointer: bool,
        #[serde(default)]
        borrow: bool,
        pid: Option<i64>,
        window: Option<u32>,
        #[serde(default)]
        more: bool,
        #[serde(default)]
        not_on: Vec<NotOn>,
    },
    Judge {
        action_id: String,
        action: Action,
        geometry: Geometry,
        pid: Option<i64>,
        window: Option<u32>,
        confirm: Confirm,
        /// What its text is made of ([`ra_embed::ShellCommand::json`]).
        words: Wording,
    },
    TypeMore(TypeMore),
    Press {
        action_id: String,
    },
    Abort {
        action_id: String,
    },
    Release {},
    Allow {
        action_id: String,
        text: String,
    },
    ShowConfirm {
        action_id: String,
        confirm: Confirm,
    },
}

/// The controls of the window in front, `rect` on the screen.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Listed {
    pid: i64,
    window: u32,
    items: Vec<Element>,
    secure: Vec<Rect>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Where {
    excluded: Vec<String>,
    allowed: AllowedApps,
}

/// The shell, asked for what only its system knows and does.
#[derive(Clone, Copy)]
struct Shell(RaExecutorSystem);

impl Shell {
    /// `None` where the shell says nothing. A form that it does not mean is a fault of the two halves of
    /// one program: it ends the session, and what was asked about is not done.
    fn asks<T: DeserializeOwned>(&self, what: Value) -> Option<T> {
        let mut answer: Option<Vec<u8>> = None;
        let what = what.to_string();
        let to = (&raw mut answer).cast();
        (self.0.ask)(self.0.context, what.as_ptr(), what.len(), to);
        answer.map(|it| serde_json::from_slice(&it).expect("the shell's answer reads"))
    }

    fn tells(&self, what: Value) {
        self.asks::<Value>(what);
    }
}

impl Core for Shell {
    fn send(&self, event: ShellEvent, _: Bytes) {
        let mut told = serde_json::to_value(&event).expect("an event is plain JSON");
        // Beside its words the shell knows no other text of a question's.
        if let ShellEvent::NeedsConfirm { confirm, .. } = &event {
            told["confirm"]["text"] = confirm.text.by_key();
        }
        // What an event does not have is left out of the messages between the two, and is never null.
        let fields = told.as_object_mut().expect("an event is an object");
        fields.retain(|_, value| !value.is_null());
        self.tells(json!({"tell": told}));
    }

    fn now_us(&self) -> Micros {
        (self.0.now_us)(self.0.context)
    }
}

/// The names of the keys that change what others do.
const MODIFIERS: [&str; 5] = ["cmd", "ctrl", "alt", "shift", "fn"];

struct Sink {
    shell: Shell,
    down: Held,
    /// The action types a text, which goes out as it is: with a modifier that is held from before its
    /// Return would be another key.
    types: bool,
}

impl EventSink for Sink {
    fn begins(&mut self, action: &Action) {
        self.types = matches!(action, Action::Type { .. });
        self.shell.tells(json!({"do": "begin"}));
    }

    fn pointer(&self) -> Point {
        let at = self.shell.asks(json!({"read": "pointer"}));
        at.expect("the system says where the pointer is")
    }

    fn post(&mut self, step: &Step) -> Result<(), String> {
        let mut after = self.down.clone();
        after.note(step);
        let is_modifier = |name: &str| MODIFIERS.contains(&name);
        let alone = match step {
            Step::KeyDown(key) | Step::KeyUp(key) => self.types && !is_modifier(&key.name),
            Step::Text(_) => true,
            _ => false,
        };
        let held = after.keys.iter().map(|key| key.name.as_str());
        let held: Vec<&str> = held.filter(|name| !alone && is_modifier(name)).collect();
        let event = match step {
            Step::Move(at) => json!({"move": {"at": at}}),
            Step::Drag(at, button) => json!({"drag": {"at": at, "button": button}}),
            Step::ButtonDown { button, at, click } => {
                json!({"button_down": {"at": at, "button": button, "click": click}})
            }
            Step::ButtonUp { button, at, click } => {
                json!({"button_up": {"at": at, "button": button, "click": click}})
            }
            Step::Scroll { at, dx, dy } => json!({"scroll": {"at": at, "dx": dx, "dy": dy}}),
            Step::KeyDown(key) => json!({"key_down": {"key": key.name}}),
            Step::KeyUp(key) => json!({"key_up": {"key": key.name}}),
            Step::SystemKey(key) => json!({"system_key": {"key": key.name}}),
            Step::Text(text) => json!({"text": {"text": text}}),
            Step::Wait { .. } => unreachable!("the poster waits"),
        };
        let refused = self
            .shell
            .asks(json!({"do": "post", "event": event, "held": held}));
        match refused {
            Some(why) => Err(why),
            None => {
                self.down = after;
                Ok(())
            }
        }
    }
}

struct Keyboard {
    keys: HashMap<String, u16>,
    system: HashSet<String>,
}

impl KeyMap for Keyboard {
    fn keys(&self, name: &str) -> Result<Vec<Key>, String> {
        if let Some(code) = self.keys.get(name) {
            let name = name.into();
            return Ok(vec![Key { name, code: *code }]);
        }
        Err(match self.system.contains(name) {
            true => format!(
                "`{name}` goes to the computer itself, not to an app: it is pressed alone and not held"
            ),
            false => format!(
                "`{name}` is not a key: use one character the keyboard types or one of {}",
                keys::names().collect::<Vec<_>>().join(" ")
            ),
        })
    }

    /// On a Mac's keyboard the key labelled delete deletes forwards while fn is down.
    fn chord(&self, names: &[String]) -> Result<Vec<Key>, String> {
        let forward = names.iter().any(|name| name == "fn");
        let key = |name: &String| match name.as_str() {
            "delete" | "backspace" if forward => self.keys("forwarddelete"),
            name => self.keys(name),
        };
        let each: Result<Vec<_>, _> = names.iter().map(key).collect();
        Ok(each?.concat())
    }

    fn system(&self, name: &str) -> Option<Result<Key, String>> {
        let name = self.system.get(name)?.clone();
        Some(Ok(Key { name, code: 0 }))
    }
}

impl Under for Shell {
    fn control(&self, at: Point) -> Option<Control> {
        self.asks(json!({"read": "control", "at": at}))
    }

    fn focus(&self) -> Option<Control> {
        self.asks(json!({"read": "focus"}))
    }

    fn keyboard(&self) -> Option<u64> {
        self.asks(json!({"read": "keyboard"}))
    }

    fn keeps_keyboard(&self, control: u64) -> Option<bool> {
        self.asks(json!({"read": "keeps_keyboard", "control": control}))
    }

    fn default_button(&self) -> Option<Control> {
        self.asks(json!({"read": "default_button"}))
    }

    fn written(&self) -> Option<String> {
        self.asks(json!({"read": "written"}))
    }

    /// The window says it itself: [`Self::is_unsaved`].
    fn title(&self, _: Option<Point>) -> Option<String> {
        None
    }

    fn is_unsaved(&self, at: Option<Point>, _: &[String]) -> bool {
        self.asks(json!({"read": "unsaved", "at": at}))
            .unwrap_or(false)
    }

    fn selection(&self, item: Option<Point>) -> Option<Selected> {
        self.asks(json!({"read": "selection", "at": item}))
    }

    fn windows(&self, at: Point) -> Vec<WindowAt> {
        self.asks(json!({"read": "windows", "at": at}))
            .unwrap_or_default()
    }

    fn window(&self, at: Point) -> Option<u32> {
        self.asks(json!({"read": "window", "at": at}))
    }

    fn front(&self) -> Option<(i64, Option<u32>)> {
        self.asks(json!({"read": "front"}))
    }

    fn has_keyboard(&self, pid: i64) -> Option<u32> {
        self.asks(json!({"read": "has_keyboard", "pid": pid}))
    }
}

/// The shell answers what is done to a control in any case.
const ANSWERS: &str = "the shell says what became of it";

impl Controls for Shell {
    /// The number the shell gave it.
    type One = u64;

    fn find(&self, listed: &Element, pid: i64, point: Point) -> Result<u64, Miss> {
        let what = json!({"read": "find", "listed": listed, "pid": pid, "at": point});
        self.asks::<Result<u64, Miss>>(what).expect(ANSWERS)
    }

    fn value(&self, control: &u64) -> Option<Holds> {
        self.asks(json!({"read": "value", "control": control}))
    }

    fn press(&self, control: &u64) -> Call {
        let what = json!({"do": "press", "control": control});
        self.asks(what).expect(ANSWERS)
    }

    fn focus(&self, control: &u64) -> Call {
        let what = json!({"do": "focus", "control": control});
        self.asks(what).expect(ANSWERS)
    }

    fn has_keyboard(&self, control: &u64) -> bool {
        self.keeps_keyboard(*control) == Some(true)
    }

    fn out_of_sight(
        &self,
        role: ElementRole,
        name: &str,
        place: Point,
        table: &Table,
        visible: &Rect,
    ) -> Result<u64, Miss> {
        let what = json!({
            "read": "out_of_sight", "role": role, "name": name, "at": place, "pid": table.pid,
            "window": table.window, "visible": visible,
        });
        self.asks::<Result<u64, Miss>>(what).expect(ANSWERS)
    }

    fn in_sight(&self, control: &u64, visible: &Rect) -> bool {
        self.asks(json!({"read": "in_sight", "control": control, "visible": visible}))
            .unwrap_or(false)
    }

    fn scroll_into_view(&self, control: &u64) -> Call {
        let what = json!({"do": "scroll_into_view", "control": control});
        self.asks(what).expect(ANSWERS)
    }

    fn a_page_nearer(&self, control: &u64) -> Option<Box<dyn Fn() -> Call + '_>> {
        let page: u64 = self.asks(json!({"read": "page", "control": control}))?;
        Some(Box::new(move || {
            let what = json!({"do": "scroll_page", "page": page});
            self.asks(what).expect(ANSWERS)
        }))
    }
}

impl Opener for Shell {
    fn file(&self, target: &str, within: Option<&str>) -> Option<Named> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct File {
            path: std::path::PathBuf,
            within: Option<(String, Option<String>)>,
        }
        let read: File = self.asks(json!({"read": "file", "target": target, "app": within}))?;
        Some(Named {
            path: read.path,
            within: read.within,
        })
    }

    fn open(&self, what: &Opening) -> Result<Option<String>, String> {
        let what = json!({
            "do": "open", "target": what.target, "app": what.within, "prefer": what.prefer,
            "window": what.window,
        });
        self.asks::<Result<Option<String>, String>>(what)
            .expect(ANSWERS)
    }
}

fn starts(config: &[u8], parts: Parts, shell: Shell) -> Executor {
    let config = serde_json::from_slice(config).unwrap_or_default();
    let (rules, wrong) = Rules::read(keyboard::System::Mac, &config);
    if let Some(why) = wrong {
        shell.tells(json!({"wrong": why.shown()}));
    }
    let never = parts.never.into_iter().map(|one| {
        let combo = Combo {
            mods: one.held,
            key: one.key,
        };
        (combo, one.does)
    });
    let system = System {
        sink: Box::new(Sink {
            shell,
            down: Held::default(),
            types: false,
        }),
        keys: Arc::new(Keyboard {
            keys: parts.keys,
            system: parts.system_keys,
        }),
        under: Arc::new(shell),
        opener: Box::new(shell),
        controls: Box::new(move || shell),
        never: never.collect(),
    };
    Executor::start(Arc::new(shell), system, rules)
}

impl RaExecutor {
    fn hears(&self, said: Said) {
        let executor = &self.0;
        match said {
            Said::Command(command) => self.carries_out(command),
            Said::Controls(listed) => executor.controls(listed.map(|read| Table {
                pid: read.pid,
                window: read.window,
                items: read.items,
                secure: read.secure,
                truncated: false,
            })),
            Said::Landing(Where { excluded, allowed }) => {
                executor.may_land(Landing { excluded, allowed });
            }
            Said::Yes(action) => executor.user_said_yes(&action),
        }
    }

    fn carries_out(&self, command: Command) {
        let executor = &self.0;
        match command {
            Command::Post {
                action_id,
                action,
                geometry,
                background,
                pointer,
                borrow,
                pid,
                window,
                more,
                not_on,
            } => executor.post(Post {
                action_id,
                action,
                geometry,
                background,
                pointer,
                borrow,
                pid,
                window,
                more,
                not_on,
            }),
            Command::Judge {
                action_id,
                action,
                geometry,
                pid,
                window,
                confirm,
                words,
            } => {
                let post = Post {
                    action_id,
                    action,
                    geometry,
                    background: false,
                    pointer: true,
                    borrow: false,
                    pid,
                    window,
                    more: false,
                    not_on: Vec::new(),
                };
                let text = words;
                executor.judge(post, Confirm { text, ..confirm });
            }
            Command::TypeMore(more) => executor.type_more(more),
            Command::Press { action_id } => executor.press(&action_id),
            Command::Abort { action_id } => executor.abort(&action_id),
            Command::Release {} => executor.release_all(),
            Command::Allow { action_id, text } => executor.allow(&action_id, &text),
            Command::ShowConfirm { action_id, confirm } => {
                executor.question_shown(&action_id, &confirm.text);
            }
        }
    }
}

/// # Safety
/// As the header says for `ra_executor_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_executor_new(
    session: *const RaSession,
    config: *const u8,
    config_len: usize,
    parts: *const u8,
    parts_len: usize,
    system: *const RaExecutorSystem,
) -> *mut RaExecutor {
    border(
        |_| std::ptr::null_mut(),
        || {
            // SAFETY: the caller's promise for all four.
            let (session, config, parts, system) = unsafe {
                (
                    session.as_ref(),
                    bytes(config, config_len),
                    bytes(parts, parts_len),
                    &*system,
                )
            };
            let parts = serde_json::from_slice(parts).expect("the shell's parts read");
            let start = || starts(config, parts, Shell(*system));
            // What breaks in its work breaks the session.
            let faults = session.map(|session| session.faults().clone());
            let started = faults.unwrap_or_else(Faults::default).hears(start);
            started.map_or(std::ptr::null_mut(), |started| {
                Box::into_raw(Box::new(RaExecutor(started)))
            })
        },
    )
}

/// # Safety
/// As the header says for `ra_executor_tell`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_executor_tell(
    executor: *const RaExecutor,
    json: *const u8,
    len: usize,
) -> bool {
    border(
        |_| false,
        || {
            // SAFETY: the caller's promise.
            let (executor, json) = unsafe { (&*executor, bytes(json, len)) };
            let said = serde_json::from_slice(json);
            said.map(|said| executor.hears(said)).is_ok()
        },
    )
}

/// # Safety
/// As the header says for `ra_executor_answer`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_executor_answer(answer: *mut c_void, json: *const u8, len: usize) {
    border(drop, || {
        // SAFETY: `answer` is the one that [`Shell::asks`] waits with, and the caller promises that
        // `json` is valid for `len` bytes.
        unsafe { *answer.cast::<Option<Vec<u8>>>() = Some(bytes(json, len).to_vec()) };
    });
}

/// # Safety
/// As the header says for `ra_executor_close`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_executor_close(executor: *const RaExecutor) {
    // SAFETY: the caller's promise.
    border(drop, || unsafe { &*executor }.0.close());
}

/// # Safety
/// As the header says for `ra_executor_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_executor_free(executor: *mut RaExecutor) {
    border(drop, || {
        if !executor.is_null() {
            // SAFETY: the caller's promise: it came from `ra_executor_new` and is not used again.
            let executor = unsafe { Box::from_raw(executor) };
            executor.0.close();
        }
    });
}
