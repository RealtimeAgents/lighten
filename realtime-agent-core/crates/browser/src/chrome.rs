//! A browser of our own: the user's Chrome, Edge or Chromium, started without a window and with a
//! profile that is not theirs. The jobs of one program share it, each in a window of its own that
//! nobody sees ([`Window`]), so that a sign-in in that profile holds for all; the last one to go
//! closes it.

use std::collections::HashMap;
use std::io::{Read, pipe};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ra_words::{Wording, say};
use serde_json::{Value, json};

use crate::cdp::{Cdp, Fault, Told};
use crate::find::Found;

/// How long the browser may take to say that it is there: its first start makes the profile.
const START: Duration = Duration::from_secs(60);
/// How long a request that only says something may take.
pub const SOON: Duration = Duration::from_secs(20);
/// The parts of one action follow each other sooner than this.
const BETWEEN: Duration = Duration::from_millis(120);
/// How long the browser has to put its profile in order before it is killed.
const TO_LEAVE: Duration = Duration::from_secs(5);

/// Run in each document before its own scripts. A list to choose from opens as a window of the
/// system's, which no picture of the page has: with this it is a part of the page.
const FIRST: &str = "(() => { const sheet = new CSSStyleSheet(); \
    const lists = 'select:not([multiple]):not([size])'; \
    sheet.replaceSync(`${lists}, ${lists}::picker(select) { appearance: base-select }`); \
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet]; })()";

/// Run there too. A field can hand the keyboard on to a password field in the middle of a text whose keys
/// are all on their way: the page hears of none that would write into one.
const GUARD: &str = "(() => { const guards = (event) => { const at = event.composedPath()[0]; \
    if (!event.isTrusted || at?.localName !== 'input' || at.type !== 'password') return; \
    if (event.type !== 'beforeinput' && (event.key === 'Enter' || event.key.length !== 1 || \
    event.ctrlKey || event.metaKey || event.altKey)) return; \
    event.preventDefault(); event.stopImmediatePropagation(); }; \
    for (const type of ['keydown', 'keypress', 'beforeinput']) \
    addEventListener(type, guards, true); })()";

/// How a browser is started, whoever is to use it.
#[derive(Debug, Clone)]
pub struct Start {
    pub found: Found,
    pub profile: PathBuf,
    /// Of the user's own, after ours.
    pub arguments: Vec<String>,
}

/// For its first page: no word of a first start, no question about the system's own store for
/// passwords, nothing fetched that nobody asked for.
const ALWAYS: [&str; 6] = [
    "--no-first-run",
    "--no-default-browser-check",
    "--password-store=basic",
    "--use-mock-keychain",
    "--disable-background-networking",
    "--disable-features=Translate,MediaRouter",
];
const UNSEEN: [&str; 4] = [
    "--headless=new",
    "--remote-debugging-pipe",
    "--mute-audio",
    "--disable-dev-shm-usage",
];

/// The variables a window needs on Linux, beside those any program gets.
const FOR_WINDOWS: [&str; 5] = [
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "XDG_RUNTIME_DIR",
    "DBUS_SESSION_BUS_ADDRESS",
];

impl Start {
    fn command(&self) -> Command {
        let mut command = Command::new(&self.found.program);
        // A key may be in the app's environment, and is not the browser's.
        command.env_clear();
        let passed = ra_cli_agent::process::PASSED.iter().chain(&FOR_WINDOWS);
        for name in passed.chain(&["PATH"]) {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        let mut profile = std::ffi::OsString::from("--user-data-dir=");
        profile.push(&self.profile);
        command.arg(profile).args(ALWAYS);
        command.stdin(Stdio::null()).stdout(Stdio::null());
        command
    }

    /// The same browser with its window, for the user to sign in somewhere: nothing here looks on.
    pub fn shown(&self, address: &str) -> Result<Child, Wording> {
        self.make_profile()?;
        let mut command = self.command();
        command.args(&self.arguments).arg(address);
        let started = command.stderr(Stdio::null()).spawn();
        started.map_err(|error| self.not_started(error.to_string()))
    }

    fn make_profile(&self) -> Result<(), Wording> {
        let made = std::fs::create_dir_all(&self.profile);
        made.map_err(|error| self.not_started(format!("{}: {error}", self.profile.display())))
    }

    fn not_started(&self, why: impl Into<Wording>) -> Wording {
        say!("browser.not_started", name = &self.found.name, why = why)
    }
}

/// A page's own question or word, which holds it until it is answered.
#[derive(Debug, Clone, PartialEq)]
pub struct Dialog {
    /// Which of the browser's it is: two can say the same.
    pub number: u64,
    pub kind: String,
    pub text: String,
}

/// One page.
#[derive(Debug)]
pub struct Tab {
    pub target: String,
    pub session: String,
    /// Counts the browser's pages from 1.
    pub number: u32,
    /// The window it is in, by the job it is for.
    window: u64,
    state: Mutex<TabState>,
}

#[derive(Debug, Default)]
struct TabState {
    url: String,
    title: String,
    /// The sessions of frames that are in a process of their own, by the frame's id.
    frames: HashMap<String, String>,
    /// Its newest picture, a JPEG: how it looks until another comes.
    shot: Option<Arc<Vec<u8>>>,
    /// Counts its pictures.
    shots: u64,
    /// How many it had of the addresses it showed before.
    shots_before: u64,
    /// The last of them that the session has had.
    sent: u64,
    /// A click or a script asked it to go to another address, or to open one beside it.
    is_to_go: bool,
    /// Its own document, or what that fetches, is on the way.
    loading: bool,
    /// All of the document's own text is there.
    is_text_there: bool,
}

impl Tab {
    fn lock(&self) -> MutexGuard<'_, TabState> {
        self.state.lock().expect("no holder panics")
    }

    pub fn url(&self) -> String {
        self.lock().url.clone()
    }

    pub fn title(&self) -> String {
        self.lock().title.clone()
    }

    pub fn frames(&self) -> HashMap<String, String> {
        self.lock().frames.clone()
    }

    /// Its newest picture and which one of its that is.
    pub fn shot(&self) -> Option<(u64, Arc<Vec<u8>>)> {
        let state = self.lock();
        Some((state.shots, state.shot.clone()?))
    }

    /// Whether there is a picture of what it shows now, and not of the address before.
    pub fn is_drawn(&self) -> bool {
        let state = self.lock();
        state.shots > state.shots_before
    }

    /// The session has had the picture `nth`.
    pub fn is_sent(&self, nth: u64) {
        self.lock().sent = nth;
    }

    /// Whether the session has had a picture of what it shows now.
    pub fn is_seen(&self) -> bool {
        let state = self.lock();
        state.sent > state.shots_before
    }

    pub fn is_to_go(&self) -> bool {
        self.lock().is_to_go
    }

    /// What it was asked before is over.
    pub fn stays(&self) {
        self.lock().is_to_go = false;
    }

    pub fn is_loading(&self) -> bool {
        self.lock().loading
    }

    /// Whether it can be read by now. One that has just opened has no address yet.
    pub fn is_text_there(&self) -> bool {
        let state = self.lock();
        !state.url.is_empty() && (state.is_text_there || !state.loading)
    }
}

/// A file that came down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    guid: String,
    name: String,
    pub path: Option<PathBuf>,
}

#[derive(Default)]
struct State {
    tabs: Vec<Arc<Tab>>,
    /// The page each window shows.
    current: HashMap<u64, String>,
    windows: u64,
    pages: u32,
    downloads: HashMap<u64, Vec<Download>>,
    /// Which window each frame is in, also one that is gone: what comes down begins in a frame.
    frames: HashMap<String, u64>,
    dialogs: HashMap<String, Dialog>,
    asked: u64,
    gone: bool,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    /// The pages' size.
    size: [u32; 2],
}

pub struct Chrome {
    ears: Arc<Ears>,
    child: Mutex<Child>,
}

/// What hears the browser, on the thread that reads: that thread must not be the one to close it, so
/// it has no hold on [`Chrome`].
pub struct Ears {
    cdp: Cdp,
    shared: Arc<Shared>,
    /// Where files come down, before each is given its name and its place.
    coming: PathBuf,
}

impl Deref for Chrome {
    type Target = Ears;

    fn deref(&self) -> &Ears {
        &self.ears
    }
}

/// The page that a session is of, or of a frame in.
fn page_of(state: &State, session: &str) -> Option<Arc<Tab>> {
    let mut tabs = state.tabs.iter();
    let page = tabs.find(|tab| {
        tab.session == session || tab.lock().frames.values().any(|frame| *frame == session)
    });
    page.cloned()
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("no holder panics")
    }
}

impl Chrome {
    pub fn start(start: &Start, size: [u32; 2]) -> Result<Arc<Self>, Wording> {
        start.make_profile()?;
        let coming = start.profile.join("Coming down");
        let broken = |error: std::io::Error| start.not_started(error.to_string());
        let (orders, out) = pipe().map_err(broken)?;
        let (input, tells) = pipe().map_err(broken)?;
        let mut command = start.command();
        command
            .args(UNSEEN)
            .arg(format!("--window-size={},{}", size[0], size[1]))
            .stderr(Stdio::piped());
        // Nothing on Unix; on Windows the handles, which are kept until the browser has them.
        #[allow(clippy::let_unit_value)]
        let given = pipes::give(&mut command, orders, tells).map_err(broken)?;
        command.args(&start.arguments).arg("about:blank");
        let mut child = command.spawn().map_err(broken)?;
        // With our own copies of the two ends gone, the pipes close when the browser does.
        drop((command, given));
        let mut errors = child.stderr.take().expect("it is piped");
        let said = Arc::new(Mutex::new(Vec::new()));
        let keeps = said.clone();
        std::thread::spawn(move || {
            let mut piece = [0; 4096];
            while let Ok(length @ 1..) = errors.read(&mut piece) {
                let mut said = keeps.lock().expect("no holder panics");
                // What it says at its start is of use; the rest only has to be taken.
                if said.len() < 1 << 14 {
                    said.extend_from_slice(&piece[..length]);
                }
            }
        });
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            changed: Condvar::new(),
            size,
        });
        let hears: Arc<OnceLock<Arc<Ears>>> = Arc::default();
        let cdp = {
            let (hears, leaves) = (hears.clone(), shared.clone());
            Cdp::start(
                out,
                input,
                move |told| {
                    // It says nothing before it is asked to.
                    if let Some(ears) = hears.get() {
                        ears.hear(told);
                    }
                },
                move || {
                    leaves.lock().gone = true;
                    leaves.changed.notify_all();
                },
            )
        };
        let ears = Arc::new(Ears {
            cdp,
            shared,
            coming,
        });
        let _ = hears.set(ears.clone());
        let chrome = Arc::new(Self {
            ears,
            child: Mutex::new(child),
        });
        let ready = chrome.prepare();
        ready.map_err(|fault| {
            let said = said.lock().expect("no holder panics");
            let said = String::from_utf8_lossy(&said);
            // Another copy that has the profile takes over what this one was to show, and it ends.
            let last = said.lines().rev().find(|line| !line.trim().is_empty());
            let why = match (&fault, last) {
                (Fault::Gone, Some(last)) => say!("browser.said", what = last.trim()),
                (Fault::Gone, None) => say!("browser.in_use"),
                _ => fault.to_string().into(),
            };
            start.not_started(why)
        })?;
        Ok(chrome)
    }

    fn prepare(&self) -> Result<(), Fault> {
        self.cdp.ask(
            "",
            "Target.setDiscoverTargets",
            json!({"discover": true}),
            START,
        )?;
        let attach = json!({"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true});
        self.cdp.ask("", "Target.setAutoAttach", attach, SOON)?;
        let down = json!({
            "behavior": "allowAndName", "downloadPath": self.coming, "eventsEnabled": true,
        });
        self.cdp
            .ask("", "Browser.setDownloadBehavior", down, SOON)?;
        Ok(())
    }
}

impl Ears {
    /// Runs on the thread that reads: it only tells the browser, and never asks.
    fn hear(&self, told: Told) {
        let Told {
            session,
            method,
            params,
        } = told;
        let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
        let mut state = self.shared.lock();
        let of = |state: &State, session: &str| {
            let mut tabs = state.tabs.iter();
            tabs.find(|tab| tab.session == session).cloned()
        };
        match method.as_str() {
            "Page.screencastFrame" => {
                let ack = json!({"sessionId": params["sessionId"]});
                self.cdp.tell(&session, "Page.screencastFrameAck", ack);
                let (Some(tab), Some(data)) = (of(&state, &session), params["data"].as_str())
                else {
                    return;
                };
                let Ok(jpeg) = STANDARD.decode(data) else {
                    return;
                };
                let mut own = tab.lock();
                own.shots += 1;
                own.shot = Some(Arc::new(jpeg));
            }
            "Target.attachedToTarget" => {
                let info = &params["targetInfo"];
                let (own, target) = (text(&params["sessionId"]), text(&info["targetId"]));
                let attach = json!({
                    "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true,
                });
                match info["type"].as_str() {
                    Some("page") => {
                        let opener = text(&info["openerId"]);
                        let opener = state.tabs.iter().find(|tab| tab.target == opener);
                        // The one that is there from the start is nobody's.
                        let window = opener.map_or(0, |opener| opener.window);
                        state.pages += 1;
                        let tab = Arc::new(Tab {
                            number: state.pages,
                            window,
                            state: Mutex::new(TabState {
                                url: text(&info["url"]),
                                title: text(&info["title"]),
                                ..TabState::default()
                            }),
                            session: own.clone(),
                            target: target.clone(),
                        });
                        state.tabs.push(tab);
                        if window != 0 {
                            self.looks_at(&own);
                            state.current.insert(window, target);
                        }
                        self.cdp.tell(&own, "Target.setAutoAttach", attach);
                        // One that a script opened goes nowhere before this, told to wait or not.
                        self.cdp
                            .tell(&own, "Runtime.runIfWaitingForDebugger", json!({}));
                    }
                    Some("iframe") => {
                        // Under a page, or under another frame of it.
                        if let Some(page) = page_of(&state, &session) {
                            page.lock().frames.insert(target.clone(), own.clone());
                            state.frames.insert(target, page.window);
                            self.cdp.tell(&own, "Accessibility.enable", json!({}));
                            self.readies(&own);
                            self.cdp.tell(&own, "Target.setAutoAttach", attach);
                        }
                    }
                    _ => {}
                }
            }
            "Target.detachedFromTarget" => {
                let own = text(&params["sessionId"]);
                for tab in &state.tabs {
                    tab.lock().frames.retain(|_, frame| *frame != own);
                }
                if let Some(at) = state.tabs.iter().position(|tab| tab.session == own) {
                    let gone = state.tabs.remove(at);
                    state.dialogs.remove(&gone.target);
                    let shown = state.current.get(&gone.window) == Some(&gone.target);
                    let before = state.tabs.iter().rfind(|tab| tab.window == gone.window);
                    let before = before.map(|tab| tab.target.clone());
                    if shown && gone.window != 0 {
                        match before {
                            Some(before) => {
                                self.shows(&state, &before);
                                state.current.insert(gone.window, before);
                            }
                            None => drop(state.current.remove(&gone.window)),
                        }
                    }
                }
            }
            "Target.targetInfoChanged" => {
                let info = &params["targetInfo"];
                let target = info["targetId"].as_str().unwrap_or_default();
                if let Some(tab) = state.tabs.iter().find(|tab| tab.target == target) {
                    let mut own = tab.lock();
                    (own.url, own.title) = (text(&info["url"]), text(&info["title"]));
                }
            }
            "Page.frameRequestedNavigation" | "Page.windowOpen" => {
                let beside = method == "Page.windowOpen" || params["disposition"] != "currentTab";
                let tab = page_of(&state, &session);
                if let Some(tab) = tab.filter(|tab| beside || params["frameId"] == *tab.target) {
                    tab.lock().is_to_go = true;
                }
            }
            "Page.frameStartedLoading" | "Page.frameStoppedLoading" => {
                let tab = of(&state, &session).filter(|tab| params["frameId"] == *tab.target);
                if let Some(tab) = tab {
                    let mut own = tab.lock();
                    own.loading = method.ends_with("StartedLoading");
                    own.is_to_go = false;
                    own.is_text_there &= !own.loading;
                }
            }
            "Page.frameNavigated" if params["frame"]["parentId"].is_null() => {
                if let Some(tab) = of(&state, &session) {
                    let mut own = tab.lock();
                    own.shots_before = own.shots;
                }
            }
            "Page.domContentEventFired" => {
                if let Some(tab) = of(&state, &session) {
                    tab.lock().is_text_there = true;
                }
            }
            "Page.javascriptDialogOpening" => {
                if let Some(tab) = of(&state, &session) {
                    state.asked += 1;
                    let dialog = Dialog {
                        number: state.asked,
                        kind: text(&params["type"]),
                        text: text(&params["message"]),
                    };
                    match dialog.kind.as_str() {
                        // A word that asks nothing.
                        "alert" => self.closes_dialog(&tab, true),
                        _ => drop(state.dialogs.insert(tab.target.clone(), dialog)),
                    }
                }
            }
            "Page.javascriptDialogClosed" => {
                if let Some(tab) = of(&state, &session) {
                    state.dialogs.remove(&tab.target);
                }
            }
            "Page.frameAttached" => {
                if let Some(tab) = page_of(&state, &session)
                    && tab.window != 0
                {
                    let frame = text(&params["frameId"]);
                    state.frames.insert(frame, tab.window);
                }
            }
            "Browser.downloadWillBegin" => {
                let frame = text(&params["frameId"]);
                let from = state.tabs.iter().find(|tab| tab.target == frame);
                let window = from.map(|tab| tab.window).filter(|window| *window != 0);
                let window = window.or_else(|| state.frames.get(&frame).copied());
                // One that nobody saw begin is the only window's; of several, none is given what may
                // be another's.
                let mut windows = state.current.keys();
                let only = windows.next().filter(|_| windows.next().is_none());
                let Some(window) = window.or(only.copied()) else {
                    let which = json!({"guid": params["guid"]});
                    return self.cdp.tell("", "Browser.cancelDownload", which);
                };
                let download = Download {
                    guid: text(&params["guid"]),
                    name: text(&params["suggestedFilename"]),
                    path: None,
                };
                let all = state.downloads.entry(window);
                all.or_default().push(download);
            }
            "Browser.downloadProgress" if params["state"] == "completed" => {
                let guid = text(&params["guid"]);
                let mut all = state.downloads.values_mut().flatten();
                if let Some(one) = all.find(|one| one.guid == guid) {
                    one.path = Some(self.coming.join(&guid));
                }
            }
            _ => return,
        }
        drop(state);
        self.shared.changed.notify_all();
    }

    /// The page is drawn, listed and heard of from now on.
    fn looks_at(&self, session: &str) {
        let [width, height] = self.shared.size;
        let size = json!({
            "width": width, "height": height, "deviceScaleFactor": 1, "mobile": false,
        });
        let tell = |method, params| self.cdp.tell(session, method, params);
        tell("Emulation.setDeviceMetricsOverride", size);
        tell(
            "Emulation.setFocusEmulationEnabled",
            json!({"enabled": true}),
        );
        tell("Accessibility.enable", json!({}));
        self.readies(session);
        self.draws(session);
    }

    fn readies(&self, session: &str) {
        let tell = |method, params| self.cdp.tell(session, method, params);
        tell("Page.enable", json!({}));
        let first = json!({
            "source": format!("{FIRST}; {GUARD}"), "worldName": "realtime-agent", "runImmediately": true,
        });
        tell("Page.addScriptToEvaluateOnNewDocument", first);
    }

    /// Its picture comes now, and then whenever something of it is drawn anew.
    fn draws(&self, session: &str) {
        let [width, height] = self.shared.size;
        let how = json!({
            "format": "jpeg", "quality": 90, "maxWidth": width, "maxHeight": height,
        });
        self.cdp.tell(session, "Page.startScreencast", how);
    }

    fn shows(&self, state: &State, target: &str) {
        let tab = state.tabs.iter().find(|tab| tab.target == target);
        if let Some(tab) = tab {
            self.cdp.tell(&tab.session, "Page.bringToFront", json!({}));
            self.draws(&tab.session);
        }
    }

    pub fn closes_dialog(&self, tab: &Tab, yes: bool) {
        let answer = json!({"accept": yes});
        self.cdp
            .tell(&tab.session, "Page.handleJavaScriptDialog", answer);
    }
}

impl Chrome {
    /// A window of its own for a job, with an empty page in it.
    pub fn window(self: &Arc<Self>) -> Result<Window, String> {
        let [width, height] = self.shared.size;
        let empty = json!({
            "url": "about:blank", "newWindow": true, "width": width, "height": height,
        });
        let made = self.cdp.ask("", "Target.createTarget", empty, START)?;
        let target = made["targetId"].as_str().unwrap_or_default().to_string();
        let mut state = self.shared.lock();
        let end = Instant::now() + SOON;
        let at = loop {
            let at = state.tabs.iter().position(|tab| tab.target == target);
            if let Some(at) = at {
                break at;
            }
            let left = end.saturating_duration_since(Instant::now());
            if state.gone || left.is_zero() {
                return Err(Fault::Late.into());
            }
            let waited = self.shared.changed.wait_timeout(state, left);
            state = waited.expect("no holder panics").0;
        };
        state.windows += 1;
        let number = state.windows;
        let bare = &state.tabs[at];
        let tab = Arc::new(Tab {
            target: target.clone(),
            session: bare.session.clone(),
            number: bare.number,
            window: number,
            state: Mutex::default(),
        });
        self.looks_at(&tab.session);
        state.tabs[at] = tab;
        state.current.insert(number, target);
        drop(state);
        Ok(Window {
            chrome: self.clone(),
            number,
            acting: AtomicBool::new(false),
            touched: Mutex::new(Instant::now()),
        })
    }
}

impl Drop for Chrome {
    fn drop(&mut self) {
        self.cdp.tell("", "Browser.close", json!({}));
        let mut child = self.child.lock().expect("no holder panics");
        let end = Instant::now() + TO_LEAVE;
        while matches!(child.try_wait(), Ok(None)) {
            if Instant::now() >= end {
                // It may be gone by now.
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// A job's own part of the browser: the pages it has open, one of which shows.
pub struct Window {
    chrome: Arc<Chrome>,
    number: u64,
    acting: AtomicBool,
    /// When the hand did something in it last.
    touched: Mutex<Instant>,
}

/// While it is there, an action is under way whose outcome the page is about to show.
pub struct Acting<'a>(&'a AtomicBool);

impl Drop for Acting<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl Window {
    /// The page shows nothing new to the session before the action is over: what it did would count
    /// as something from before it. This is for one that waits for the page.
    pub fn acts(&self) -> Acting<'_> {
        self.acting.store(true, Ordering::Release);
        Acting(&self.acting)
    }

    /// The hand did a part of an action, and the next may follow at once.
    pub fn is_touched(&self) {
        *self.touched.lock().expect("no holder panics") = Instant::now();
    }

    pub fn is_acting(&self) -> bool {
        let touched = *self.touched.lock().expect("no holder panics");
        self.acting.load(Ordering::Acquire) || touched.elapsed() < BETWEEN
    }

    pub fn size(&self) -> [u32; 2] {
        self.chrome.shared.size
    }

    /// The page that shows.
    pub fn tab(&self) -> Result<Arc<Tab>, Fault> {
        let state = self.chrome.shared.lock();
        let target = state.current.get(&self.number);
        let tab = target.and_then(|target| state.tabs.iter().find(|tab| tab.target == *target));
        tab.cloned().filter(|_| !state.gone).ok_or(Fault::Gone)
    }

    /// Reads what the page is called now: the browser tells of another address by itself, and not of
    /// another title. It answers for a page that is busy too.
    pub fn names(&self, tab: &Tab) {
        let history = "Page.getNavigationHistory";
        let Ok(history) = self.ask_of(&tab.session, history, json!({}), SOON) else {
            return;
        };
        let at = history["currentIndex"].as_u64().unwrap_or_default() as usize;
        let entry = &history["entries"][at];
        if let (Some(url), Some(title)) = (entry["url"].as_str(), entry["title"].as_str()) {
            let mut own = tab.lock();
            (own.url, own.title) = (url.into(), title.into());
        }
    }

    /// Which of how many it is, from 1.
    pub fn place(&self, tab: &Tab) -> (usize, usize) {
        let state = self.chrome.shared.lock();
        let ours = || state.tabs.iter().filter(|tab| tab.window == self.number);
        let at = ours().position(|one| one.target == tab.target);
        (at.map_or(1, |at| at + 1), ours().count())
    }

    /// Shows the page after this one, or the one before.
    pub fn turns(&self, back: bool) {
        let mut state = self.chrome.shared.lock();
        let ours = state.tabs.iter().filter(|tab| tab.window == self.number);
        let ours: Vec<String> = ours.map(|tab| tab.target.clone()).collect();
        let shown = state.current.get(&self.number);
        let at = ours.iter().position(|one| Some(one) == shown).unwrap_or(0);
        let next = match back {
            true => at + ours.len() - 1,
            false => at + 1,
        };
        if ours.len() > 1 {
            let next = ours[next % ours.len()].clone();
            self.chrome.shows(&state, &next);
            state.current.insert(self.number, next);
        }
    }

    /// Closes the page that shows. The last one stays: a window without a page is none.
    pub fn closes(&self) -> Result<(), String> {
        let tab = self.tab()?;
        if self.place(&tab).1 == 1 {
            return Err("it is the only page open: open another address in it".into());
        }
        // As the user closes one: it may ask first, and is answered then.
        match self.ask_of(&tab.session, "Page.close", json!({}), SOON) {
            // It was gone before it could say so.
            Ok(_) | Err(Fault::Late) => Ok(()),
            Err(fault) => Err(fault.into()),
        }
    }

    pub fn ask(&self, method: &str, params: Value, within: Duration) -> Result<Value, Fault> {
        let tab = self.tab()?;
        self.ask_of(&tab.session, method, params, within)
    }

    pub fn ask_of(
        &self,
        session: &str,
        method: &str,
        params: Value,
        within: Duration,
    ) -> Result<Value, Fault> {
        self.chrome.cdp.ask(session, method, params, within)
    }

    pub fn ask_each_of(
        &self,
        session: &str,
        method: &str,
        each: impl IntoIterator<Item = Value>,
        within: Duration,
    ) -> Vec<Result<Value, Fault>> {
        self.chrome.cdp.ask_each(session, method, each, within)
    }

    pub fn tell_of(&self, session: &str, method: &str, params: Value) {
        self.chrome.cdp.tell(session, method, params);
    }

    /// Waits until `is` finds something in the page that shows, for `wait` at most.
    pub fn wait_for<T>(
        &self,
        wait: Duration,
        mut is: impl FnMut(&Arc<Tab>) -> Option<T>,
    ) -> Result<Option<T>, Fault> {
        let end = Instant::now() + wait;
        loop {
            if let Some(found) = is(&self.tab()?) {
                return Ok(Some(found));
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            let state = self.chrome.shared.lock();
            // What came between the look and the lock is found a moment later.
            let left = left.min(Duration::from_millis(20));
            drop(self.chrome.shared.changed.wait_timeout(state, left));
        }
    }

    /// The question the page puts, which holds it.
    pub fn dialog(&self) -> Option<Dialog> {
        let tab = self.tab().ok()?;
        self.chrome.shared.lock().dialogs.get(&tab.target).cloned()
    }

    /// Answers the question of this number, whichever page shows by now; one that is gone is not.
    pub fn answers_dialog(&self, number: u64, yes: bool) {
        let state = self.chrome.shared.lock();
        let tab = state.tabs.iter().find(|tab| {
            let asks = state.dialogs.get(&tab.target);
            asks.is_some_and(|dialog| dialog.number == number)
        });
        if let Some(tab) = tab {
            self.chrome.closes_dialog(tab, yes);
        }
    }

    /// The names of the files that came down for it whole.
    pub fn has_files(&self) -> Vec<String> {
        let state = self.chrome.shared.lock();
        let all = state.downloads.get(&self.number).into_iter().flatten();
        let whole = all.filter(|one| one.path.is_some());
        whole.map(|one| one.name.clone()).collect()
    }

    /// Puts the files that came down for it into `folder` and says where each is; `None` for one
    /// that did not come whole.
    pub fn takes_files(&self, folder: &Path) -> Vec<(String, Option<PathBuf>)> {
        let all = self.chrome.shared.lock().downloads.remove(&self.number);
        let all = all.unwrap_or_default().into_iter();
        all.map(|one| {
            let to = one.path.and_then(|from| moved(&from, folder, &one.name));
            (one.name, to)
        })
        .collect()
    }
}

/// The file under its own name in `folder`, with a number where there is one of that name.
pub fn moved(from: &Path, folder: &Path, name: &str) -> Option<PathBuf> {
    let name = Path::new(name).file_name()?;
    let (stem, end) = (Path::new(name).file_stem()?, Path::new(name).extension());
    std::fs::create_dir_all(folder).ok()?;
    let named = |n: u32| {
        let mut full = stem.to_os_string();
        if n > 1 {
            full.push(format!(" ({n})"));
        }
        if let Some(end) = end {
            full.push(".");
            full.push(end);
        }
        folder.join(full)
    };
    // The name is taken with an empty file of ours: another job may be putting one of that name there
    // now, and so may the user.
    let to = (1..)
        .map(named)
        .find_map(|to| match std::fs::File::create_new(&to) {
            Ok(_) => Some(Some(to)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => None,
            Err(_) => Some(None),
        })??;
    // The two may be on two disks.
    let there = std::fs::rename(from, &to).or_else(|_| {
        std::fs::copy(from, &to)?;
        std::fs::remove_file(from)
    });
    if there.is_err() {
        let _ = std::fs::remove_file(&to);
    }
    there.ok().map(|()| to)
}

impl Drop for Window {
    fn drop(&mut self) {
        let mut state = self.chrome.shared.lock();
        state.current.remove(&self.number);
        state.downloads.remove(&self.number);
        state.frames.retain(|_, window| *window != self.number);
        for tab in state.tabs.iter().filter(|tab| tab.window == self.number) {
            let target = json!({"targetId": tab.target});
            self.chrome.cdp.tell("", "Target.closeTarget", target);
        }
    }
}

/// How the browser is given the two pipes it speaks over.
#[cfg(unix)]
mod pipes {
    use std::io::{PipeReader, PipeWriter, Result};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::process::CommandExt;
    use std::process::Command;

    /// It reads from its file 3 and writes to its file 4. The two ends are to be kept until it runs.
    pub fn give(
        command: &mut Command,
        orders: PipeReader,
        tells: PipeWriter,
    ) -> Result<(PipeReader, PipeWriter)> {
        // First out of the way of those two numbers.
        let away = |fd: i32| -> Result<OwnedFd> {
            // SAFETY: it makes another number for a file that is open here, closed at an exec.
            match unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 10) } {
                -1 => Err(std::io::Error::last_os_error()),
                // SAFETY: the number is new and nobody else's.
                fd => Ok(unsafe { OwnedFd::from_raw_fd(fd) }),
            }
        };
        let (reads, writes) = (away(orders.as_raw_fd())?, away(tells.as_raw_fd())?);
        let give = move || {
            // SAFETY: `dup2` may be called between a fork and an exec; what it makes stays open.
            let given = unsafe {
                [
                    libc::dup2(reads.as_raw_fd(), 3),
                    libc::dup2(writes.as_raw_fd(), 4),
                ]
            };
            match given.contains(&-1) {
                true => Err(std::io::Error::last_os_error()),
                false => Ok(()),
            }
        };
        // SAFETY: it only calls `dup2`.
        unsafe { command.pre_exec(give) };
        Ok((orders, tells))
    }
}

#[cfg(windows)]
mod pipes {
    use std::io::{PipeReader, PipeWriter, Result};
    use std::os::windows::io::AsRawHandle;
    use std::process::Command;

    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};

    /// Handles that a new process inherits, by their numbers on its command line. They are to be kept
    /// until it runs.
    pub fn give(
        command: &mut Command,
        orders: PipeReader,
        tells: PipeWriter,
    ) -> Result<(PipeReader, PipeWriter)> {
        for handle in [orders.as_raw_handle(), tells.as_raw_handle()] {
            // SAFETY: the handle is open and ours.
            if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) }
                == 0
            {
                return Err(std::io::Error::last_os_error());
            }
        }
        command.arg(format!(
            "--remote-debugging-io-pipes={},{}",
            orders.as_raw_handle() as usize,
            tells.as_raw_handle() as usize
        ));
        Ok((orders, tells))
    }
}
