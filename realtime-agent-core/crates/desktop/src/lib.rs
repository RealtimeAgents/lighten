//! The app of a desktop: an icon beside the clock, the setup's and the settings' windows, and while a
//! session runs the card, the blue cursor, the hot keys and the microphone. The Mac's `AppDelegate`.
//!
//! Every window is on the program's first thread, and so is all that is kept here. What happens
//! on another thread comes in as a [`Told`].
//!
//! What it asks of the system it runs on is in [`system`], and nothing else here is one system's own.

#![cfg(feature = "app")]

pub mod face;
pub mod figure;
pub mod glow;
pub mod keys;
pub mod live;
pub mod microphone;
pub mod programs;
pub mod services;
pub mod system;
pub mod tray;
pub mod voice;
pub mod web;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use ra_cli_agent::process::at_home;
use ra_core::Standing;
use ra_embed::{Embedded, SecretStore, ShellCommand};
use ra_protocol::app_files::AppFile;
use ra_protocol::{
    Confirm, HotkeyName, KeyPhase, LivePhase, Micros, PauseAnswer, PolicyAnswer, Rect, Speaker,
};
use ra_settings::AppConfig;
use ra_shell::avatar;
use ra_shell::bridge::{self, Request};
use ra_shell::combo::{Binding, USUAL, answers, hotkeys, ordered};
use ra_shell::config::{Folder, Keys, fill_keys, text};
use ra_shell::cursor;
use ra_shell::examples::Examples;
use ra_shell::live::Sound;
use ra_shell::live::controller::{Lack, Live, Shows, Uses};
use ra_shell::overlay::{self, Buttons, Glow, Happens, Overlay, Place, Setup, Stands, Window};
use ra_shell::pages::{self, Pages};
use ra_shell::person::{self, Input};
use ra_shell::renewal::Renewal;
use ra_shell::session::Session;
use ra_shell::sign_in::SignIn as ChatGpt;
use ra_shell::speech::Speech;
use ra_shell::storage::{Hears, models_dir};
use ra_shell::talk::{By, Change, HOLD_US, Heard, Mode, Presses, Utterance};
use ra_shell::try_voice::TryVoice;
use ra_shell::update::{Releases, Updates};
use ra_words::{Wording, say};
use serde_json::{Value, json};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopWindowTarget};
use wry::WebContext;

use self::face::{Screen, Shown};
use self::keys::{HotKeys, Pressed};
use self::live::{Around, Ears};
use self::services::{Queue, Services};
use self::system::{AT_LOGIN, Did, Held, PageWindow, SmallWindows, System};
use self::tray::{Choice, LiveStands, Repair, Tray};
use self::voice::Ask;
use self::web::Page;

/// What comes in from the other threads, the system and the pages.
pub enum Told {
    /// A page's message.
    Page(Page, String),
    /// What a page's bridge is to run.
    Script(Page, String),
    /// A page's request was answered well, and what it changed reaches a session that starts.
    Changed,
    /// Persistent was changed in Settings: the session that runs is told at once.
    Persistent,
    /// So was one of [`programs::SETTINGS`].
    Programs(&'static str),
    /// So was the language the user reads.
    Speaks,
    /// How a sign-in with ChatGPT stands: the data of `chatgpt.step`.
    SignIn(Value),
    /// Of the session with that number.
    Shown(u64, Shown),
    /// Escape, while the app listens.
    Escape,
    /// A button of the person's mouse went down.
    Pressed(Instant),
    HotKey(Pressed),
    Menu(Choice),
    /// The mouse came to the icon.
    NearIcon,
    Small(Did),
    Heard(Heard),
    /// How loud the microphone is while the talk key listens, from 0 to 1.
    Loud(f64),
    /// Of the session with that number: what Live's microphone and speakers told, for that opening
    /// of them; what the user sees of Live; a short utterance's text; and that the user is to be
    /// asked about Live.
    LiveHears(u64, u64, Sound),
    LiveShows(u64, Shows),
    LiveWrote(u64, String),
    AskLive(u64),
    /// The configuration has what Live needs only now: a session with it starts, and turns it on.
    StartLive,
    /// Settings is to open on this page.
    Settings(&'static str),
    /// The user started the app again.
    Woken,
}

type Events = EventLoopWindowTarget<Told>;
/// Hands something to the thread with the windows.
pub type Tell = Arc<dyn Fn(Told) + Send + Sync>;

/// Where the app keeps things.
#[derive(Clone)]
pub struct Home {
    pub folder: Folder,
    /// It is not the usual one: the system does not start such an app at login.
    pub is_own: bool,
    /// Of the app's pages.
    pub pages: PathBuf,
    /// Of the teams that come with it.
    pub examples: PathBuf,
    /// What the web view keeps for itself.
    pub web: PathBuf,
    pub keys: Arc<dyn Keys>,
    pub sign_in: Arc<dyn SecretStore>,
    /// What Live hears and speaks with.
    pub ears: Arc<dyn Ears>,
}

/// `--folder FOLDER`: the app with a configuration of its own, which nothing it writes leaves; the
/// keys are the usual ones.
const FOLDER: &str = "--folder";

impl Home {
    fn read<S: System>(arguments: &[String]) -> Result<Self, Wording> {
        let mut rest = arguments.iter().skip_while(|one| *one != FOLDER);
        let own = match rest.next() {
            None => None,
            Some(_) => Some(rest.next().ok_or("`--folder` needs a folder")?),
        };
        let (folder, web) = match own {
            Some(own) => (Folder(own.into()), AppFile::Web.within(own.as_ref())),
            None => (
                Folder::usual()?,
                S::local_folder()?.join(AppFile::Web.name()),
            ),
        };
        Ok(Self {
            folder,
            is_own: own.is_some(),
            pages: web::folder()?,
            examples: web::beside("examples")?,
            web,
            keys: S::keys(),
            sign_in: {
                let sign_in = S::sign_in();
                ra_settings::use_sign_in(sign_in.clone());
                sign_in
            },
            ears: S::ears(),
        })
    }
}

/// A session with what sees the person's input for it.
struct Running<S: System> {
    session: Arc<Session>,
    // Before the session stops: a watch that is still there would hold it.
    watch: Option<S::Watch>,
    config: Value,
    /// How its models work together, as it started with them.
    in_use: Value,
    /// None before the core has said so.
    stands: Option<Standing>,
    live: Live,
    around: Rc<Around>,
    /// Why Live cannot be turned on, as of the last look ([`App::look`]).
    lack: Option<Lack>,
}

impl<S: System> Drop for Running<S> {
    fn drop(&mut self) {
        self.live.stop();
        self.watch = None;
        self.session.stop();
    }
}

/// A question must be on the screen this long before a yes counts: a click that was on its way
/// to something else is none.
const READ: Duration = Duration::from_millis(500);
/// A page says that its button was pressed this soon after the mouse was.
const PRESS: Duration = Duration::from_secs(1);

/// Words on the screen that the person may answer, and how they answered.
#[derive(Default)]
struct Asked {
    question: Option<(Confirm, Instant)>,
    /// The mouse itself pressed the question's button.
    pressed: bool,
    /// Keeps its two keys from the program in front.
    _keys: Option<Held>,
}

pub struct App<S: System> {
    tell: Tell,
    home: Home,
    services: Arc<Services>,
    queue: Queue<S>,
    voice: Sender<Ask>,
    context: WebContext,
    windows: HashMap<Page, S::Web>,
    /// Pages that asked for their first events: those that came before wait in `waiting`.
    ready: Vec<Page>,
    waiting: HashMap<Page, Vec<String>>,

    /// None where no taskbar is, in a test.
    tray: Option<Tray>,
    keys: Option<HotKeys>,
    bindings: Vec<Binding>,
    session: Option<Running<S>>,
    /// Sessions so far: what a stopped one still tells is dropped.
    number: u64,
    problem: Option<Problem>,
    /// Why other programs are not let in though the configuration says so.
    not_served: Option<Wording>,
    /// What the configuration has that nothing reads.
    unread: Option<Wording>,
    /// What the pages know of the language the user reads (`system.info`).
    speaks: Value,
    renewal: Renewal,
    /// The page was told this of the session.
    told: Value,
    /// And this of a newer version.
    told_of_update: Value,

    display: Option<u32>,
    /// Where it was at the last look, and when that was.
    place: Option<Place>,
    placed: Instant,
    /// When and where the small windows are, and where they were put last. With a session, or while the figure
    /// is beside the setup's window.
    overlay: Option<Overlay>,
    stands: Option<Stands>,
    small: Option<S::Small>,
    /// The last press was meant for Stop, if it was on that ([`Overlay::press`]).
    stop_is_meant: bool,
    /// Of the figure's menu.
    bubbles: Vec<Value>,
    /// A program acts through MCP.
    is_driven: bool,
    /// Whether clicks go through the figure's window now; none before it has been said.
    figure_passes: Option<bool>,
    asked: Asked,
    /// When the mouse was last pressed by the person, in milliseconds of `begun`.
    pressed_ms: Arc<AtomicU64>,
    /// The question is on the screen, and its keys count.
    question_seen: Arc<AtomicBool>,
    /// Where the card's arrow is, while it is there.
    arrow: Arc<Mutex<Option<Rect>>>,
    begun: Instant,

    /// Where the big cursor's page knows the pointer to be.
    pointer: [f64; 2],
    /// The small light.
    glow: Option<Held>,
    live_is_on: bool,
    /// The window that was in front last, but for the card's and the cursor's.
    before: Option<S::Window>,

    presses: Presses,
    utterance: Utterance,
    listens: Arc<AtomicBool>,
    writing: bool,
    held: Option<Instant>,

    /// The session that starts next turns Live on.
    live_at_start: bool,
    /// Since when the user is asked about Live.
    asks_live: Option<Instant>,
    looked: Instant,
}

/// Why no session runs, and what the user can do about it.
struct Problem {
    words: Wording,
    repair: Repair,
}

impl From<Wording> for Problem {
    fn from(words: Wording) -> Self {
        let repair = Repair::Look;
        Self { words, repair }
    }
}

impl From<String> for Problem {
    fn from(words: String) -> Self {
        Wording::from(words).into()
    }
}

/// How the app is told that it starts in the place of one that is ending.
const AGAIN: &str = "--again";

/// Starts the app once more; it waits until this one has ended.
fn again<S: System>() -> Result<(), String> {
    let same = std::env::args().skip(1);
    let same = same.filter(|one| ![AT_LOGIN, AGAIN].contains(&one.as_str()));
    let started = S::program()?.args(same).arg(AGAIN).spawn();
    started.map(drop).map_err(|error| error.to_string())
}

/// How often the app looks whether a change of the settings is due, and the displays are as they
/// were.
const LOOK: Duration = Duration::from_millis(500);
/// How often the big cursor's page is told where the pointer is.
const FOLLOW: Duration = Duration::from_millis(16);

/// The program of the app, on the system `S`.
pub fn run<S: System>(arguments: &[String]) -> ExitCode {
    let has = |flag: &str| arguments.iter().any(|one| one == flag);
    ra_browser::job::install();
    // Until the configuration is read.
    let speaks = || ra_words::speak(ra_words::choose(None, &S::languages()));
    if let Err(why) = S::begin() {
        speaks();
        S::tell(&say!("start.cannot", why = why));
        return ExitCode::FAILURE;
    }
    let events = EventLoopBuilder::<Told>::with_user_event().build();
    let proxy = events.create_proxy();
    let woken = proxy.clone();
    let Some(only) = S::only(has(AGAIN), move |choice| {
        let _ = woken.send_event(choice.map_or(Told::Woken, Told::Menu));
    }) else {
        return ExitCode::SUCCESS;
    };
    let tell: Tell = Arc::new(move |told| {
        // It fails only once the app has ended.
        let _ = proxy.send_event(told);
    });
    speaks();
    let home = Home::read::<S>(arguments);
    let app = home.and_then(|home| App::<S>::new(tell, home, Some(Tray::new::<S>()?)));
    let mut app = match app {
        Ok(app) => app,
        Err(why) => {
            S::tell(&why);
            return ExitCode::FAILURE;
        }
    };
    let at_login = has(AT_LOGIN);
    // It ends the program itself, so what must be given back is given back in the loop.
    let mut only = Some(only);
    events.run(move |event, events, flow| {
        match event {
            Event::NewEvents(StartCause::Init) => app.begin(events, at_login),
            Event::UserEvent(told) => app.told(events, told, flow),
            Event::WindowEvent {
                window_id, event, ..
            } => {
                let page = app.windows.iter();
                let mut page = page.filter(|(_, web)| web.id() == window_id);
                if let Some(page) = page.next().map(|(page, _)| *page) {
                    app.window(events, page, &event, flow);
                }
            }
            Event::LoopDestroyed => {
                app.session = None;
                app.glow = None;
                drop(only.take());
                return;
            }
            _ => {}
        }
        if *flow != ControlFlow::Exit {
            *flow = ControlFlow::WaitUntil(app.tick(events));
        }
    })
}

impl<S: System> App<S> {
    pub fn new(tell: Tell, home: Home, tray: Option<Tray>) -> Result<Self, Wording> {
        let page = |page: Page, name: &'static str| {
            let tell = tell.clone();
            move |data: Value| {
                let script = bridge::receive(&bridge::event(name, data));
                tell(Told::Script(page, script));
            }
        };
        // The setup and Settings have the same sections: whichever is open hears it.
        let both = |name: &'static str| {
            let (setup, settings) = (page(Page::Setup, name), page(Page::Settings, name));
            move |data: Value| {
                setup(data.clone());
                settings(data);
            }
        };
        let signs_in = tell.clone();
        let speech = Speech::new(
            models_dir(&home.folder),
            S::languages(),
            Box::new(both("speech.download")),
        );
        let services = Arc::new(Services {
            pages: Pages {
                system: ra_shell::keyboard::System::HERE,
                folder: home.folder.clone(),
                keys: home.keys.clone(),
                sign_in: home.sign_in.clone(),
                hotkeys: &USUAL,
                written: Mutex::default(),
                examples: Examples(home.examples.clone()),
                displays: system::display_names::<S>,
                hears: Hears {
                    languages: S::languages(),
                    whisper: None,
                },
            },
            speech: speech.clone(),
            sign_in: ChatGpt::new(
                home.sign_in.clone(),
                Arc::new(move |step| signs_in(Told::SignIn(step))),
            ),
            try_voice: {
                let writes = speech.clone();
                let write_down = move |samples: &[f32]| writes.write_down(samples);
                TryVoice::new(
                    Box::new(microphone::open::<S>),
                    Box::new(write_down),
                    Arc::new(page(Page::Setup, "voice.heard")),
                )
            },
            updates: Updates::new(Releases::known(), S::VERSION, home.folder.clone()),
            at_login: !home.is_own,
        });
        let send = tell.clone();
        let louder = tell.clone();
        let voice = voice::start::<S>(
            speech,
            move |heard| send(Told::Heard(heard)),
            move |level| louder(Told::Loud(level)),
        );
        let send = tell.clone();
        keys::listen(move |pressed| send(Told::HotKey(pressed)));
        let send = tell.clone();
        let near = tell.clone();
        tray::listen(
            move |choice| send(Told::Menu(choice)),
            move || near(Told::NearIcon),
        );
        let mut app = Self {
            queue: Queue::new(services.clone()),
            services,
            voice,
            context: WebContext::new(Some(home.web.clone())),
            windows: HashMap::new(),
            ready: Vec::new(),
            waiting: HashMap::new(),
            tray,
            keys: None,
            bindings: Vec::new(),
            session: None,
            number: 0,
            problem: None,
            not_served: None,
            unread: None,
            speaks: Value::Null,
            renewal: Renewal::default(),
            told: Value::Null,
            told_of_update: Value::Null,
            display: None,
            place: None,
            placed: Instant::now(),
            overlay: None,
            stands: None,
            small: None,
            stop_is_meant: true,
            bubbles: Vec::new(),
            is_driven: false,
            figure_passes: None,
            asked: Asked::default(),
            pressed_ms: Arc::default(),
            question_seen: Arc::default(),
            arrow: Arc::default(),
            begun: Instant::now(),
            pointer: [f64::NAN; 2],
            glow: None,
            live_is_on: false,
            before: None,
            presses: Presses::default(),
            utterance: Utterance::default(),
            listens: Arc::default(),
            writing: false,
            held: None,
            live_at_start: false,
            asks_live: None,
            looked: Instant::now(),
            tell,
            home,
        };
        app.speaks();
        Ok(app)
    }

    /// Speaks to the user in the language their configuration names, or else in the system's, and
    /// where that is another than before, the pages hear of it once it is in place.
    fn speaks(&mut self) {
        let config = self.services.pages.folder.read_if_there();
        let speaks = pages::speaks(&config, &S::languages());
        if speaks == self.speaks {
            return;
        }
        self.speaks = speaks.clone();
        for (page, web) in &self.windows {
            web.speaks(*page);
        }
        if let Some(small) = &self.small {
            small.speaks();
        }
        self.menu_stands();
        for page in [
            Page::Setup,
            Page::Settings,
            Page::Card,
            Page::Cursor,
            Page::Avatar,
            Page::Live,
        ] {
            self.send(page, "language.changed", speaks.clone());
        }
        // What the card has as finished words.
        let stands = self.session.as_ref().and_then(|one| one.stands.clone());
        if let Some(stands) = stands {
            self.tells_standing(stands);
        }
        self.shows_question();
    }

    fn tells_standing(&mut self, stands: Standing) {
        let told = json!(stands.shown());
        self.send(Page::Avatar, "avatar.standing", told.clone());
        self.send(Page::Card, "card.standing", told);
    }

    pub fn begin(&mut self, events: &Events, at_login: bool) {
        if self.services.pages.opens_setup() {
            return self.set_up(events);
        }
        self.start(events);
        if self.session.is_none() && !at_login {
            self.settings(events, "general");
        }
    }

    // The windows.

    /// A page's window: made when it is not there.
    fn open(&mut self, events: &Events, page: Page, fragment: &str) -> Result<&S::Web, Wording> {
        if !self.windows.contains_key(&page) {
            let send = self.tell.clone();
            let hear = move |text| send(Told::Page(page, text));
            let context = &mut self.context;
            let web = S::Web::open(page, fragment, events, context, &self.home.pages, hear)?;
            self.windows.insert(page, web);
        }
        Ok(&self.windows[&page])
    }

    fn settings(&mut self, events: &Events, page: &str) {
        let there = self.windows.contains_key(&Page::Settings);
        match self.open(events, Page::Settings, page) {
            Ok(web) => web.front(),
            Err(why) => return S::tell(&why),
        }
        if there {
            self.send(Page::Settings, "settings.page", json!({"page": page}));
        }
    }

    /// While the setup is open no session runs.
    fn set_up(&mut self, events: &Events) {
        self.end();
        self.problem = None;
        if let Err(refused) = self.services.pages.begin_setup() {
            S::tell(&refused.message);
        }
        match self.open(events, Page::Setup, "") {
            Ok(web) => web.front(),
            Err(why) => S::tell(&why),
        }
    }

    fn close(&mut self, events: &Events, page: Page, flow: &mut ControlFlow) {
        self.windows.remove(&page);
        match page {
            Page::Setup => {
                self.services.sign_in.stop();
                self.services.try_voice.stop();
                self.start(events);
                let done = self.services.pages.is_set_up();
                if self.session.is_none() {
                    // Whoever skipped the account comes to the page where one is had.
                    let page = match self.problem.as_ref().map(|problem| &problem.repair) {
                        Some(Repair::SignIn | Repair::SaveKey) => "models",
                        _ => "general",
                    };
                    match done {
                        true => self.settings(events, page),
                        // It opens again where it was left at the next start.
                        false => *flow = ControlFlow::Exit,
                    }
                }
            }
            Page::Settings => self.services.sign_in.stop(),
            // No key that closes a window can reach them: they never have the keyboard.
            Page::Card | Page::Cursor | Page::Avatar | Page::Live => {}
        }
    }

    fn window(&mut self, events: &Events, page: Page, event: &WindowEvent, flow: &mut ControlFlow) {
        match (page, event) {
            (_, WindowEvent::CloseRequested) => self.close(events, page, flow),
            (page, WindowEvent::ScaleFactorChanged { .. }) if page.is_small() => {
                self.looks_at_display();
            }
            _ => {}
        }
    }

    /// A page's window, while it is there.
    pub fn web(&self, page: Page) -> Option<&S::Web> {
        self.windows.get(&page)
    }

    /// An event for a page, kept until the page asks for its first ones where it does.
    fn send(&mut self, page: Page, name: &str, data: Value) {
        self.script(page, bridge::receive(&bridge::event(name, data)));
    }

    fn script(&mut self, page: Page, script: String) {
        let waits = page.is_small() && !self.ready.contains(&page);
        match self.windows.get(&page) {
            Some(web) if !waits => web.run(&script),
            Some(_) => self.waiting.entry(page).or_default().push(script),
            None => {}
        }
    }

    // What came in.

    pub fn told(&mut self, events: &Events, told: Told, flow: &mut ControlFlow) {
        match told {
            Told::Page(page, text) => self.asked(events, page, &text, flow),
            Told::Script(page, script) => self.script(page, script),
            Told::Speaks => self.speaks(),
            Told::Changed => self.renewal.changed(Instant::now()),
            Told::Persistent => {
                let config = self.services.pages.folder.read().unwrap_or_default();
                let on = config["session"]["persistent"] == true;
                if let Some(running) = &self.session {
                    running.session.turn_persistent(on);
                }
            }
            Told::Programs(name) => self.lets_programs_in(&[name]),
            Told::SignIn(step) => {
                // A session may use it from its start on only.
                if step["step"] == "signed_in" {
                    self.renewal.changed(Instant::now());
                }
                for page in [Page::Setup, Page::Settings] {
                    self.send(page, "chatgpt.step", step.clone());
                }
            }
            Told::Shown(number, shown) if number == self.number => self.shown(events, shown),
            // A session that was stopped.
            Told::Shown(..) => {}
            Told::Escape => {
                let _ = self.voice.send(Ask::Cancel);
            }
            Told::HotKey((id, phase)) => {
                let name = self.keys.as_ref().and_then(|keys| keys.name(id));
                if let Some(name) = name {
                    self.pressed(name, phase);
                }
            }
            Told::Menu(choice) => match choice {
                Choice::Update => self.settings(events, "general/update"),
                Choice::Repair => {
                    let page = self.problem.as_ref().map(|problem| problem.repair.page());
                    self.settings(events, page.unwrap_or("general"));
                }
                Choice::Start => self.pressed(HotkeyName::Start, KeyPhase::Down),
                Choice::Stop => self.stop(),
                Choice::Live => {
                    if let Some(running) = &mut self.session {
                        running.live.toggle();
                    }
                }
                Choice::WhyNot => {
                    let lack = self.session.as_ref().and_then(|one| one.lack.as_ref());
                    self.settings(events, lack.map_or("voice", |lack| lack.page));
                }
                Choice::Persistent => self.switch_persistent(),
                Choice::Figure => {
                    let hidden = self.figure_is_hidden();
                    self.hides_figure(hidden == Some(false));
                }
                Choice::History => self.settings(events, "history"),
                Choice::Settings => self.settings(events, "general"),
                Choice::Quit => *flow = ControlFlow::Exit,
            },
            Told::NearIcon => {
                self.look();
                self.menu_stands();
            }
            Told::LiveHears(number, attempt, sound) if number == self.number => {
                if let Some(running) = &mut self.session {
                    running.live.heard(attempt, sound);
                }
            }
            Told::LiveShows(number, shows) if number == self.number => self.live_shows(shows),
            Told::LiveWrote(number, text) if number == self.number => {
                if let Some(running) = &self.session {
                    running.live.written(text);
                }
            }
            Told::AskLive(number) if number == self.number => self.ask_live(events),
            Told::LiveHears(..) | Told::LiveShows(..) | Told::LiveWrote(..) | Told::AskLive(_) => {}
            Told::StartLive => {
                self.live_at_start = true;
                self.start(events);
            }
            Told::Settings(page) => self.settings(events, page),
            Told::Pressed(at) => {
                let at = at.duration_since(self.begun).as_micros() as Micros;
                if let Some(overlay) = &mut self.overlay {
                    self.stop_is_meant = overlay.press(S::mouse().at, at);
                }
            }
            Told::Small(Did::Stop) => {
                if std::mem::replace(&mut self.stop_is_meant, true) {
                    self.stop();
                }
            }
            Told::Small(Did::Arrow) => self.send(Page::Card, "card.arrow", json!({})),
            Told::Small(Did::Typed(text)) => self.typed(text),
            Told::Heard(heard) => self.heard(&heard),
            Told::Loud(level) => self.send(Page::Avatar, "avatar.level", json!({"level": level})),
            Told::Woken => match self.windows.get(&Page::Setup) {
                Some(web) => web.front(),
                None => self.settings(events, "general"),
            },
        }
    }

    fn asked(&mut self, events: &Events, page: Page, text: &str, flow: &mut ControlFlow) {
        let Some(request) = Request::read(text) else {
            return;
        };
        let answer = match request.method.as_str() {
            "system.info" => Ok(self.speaks.clone()),
            "session.get" => Ok(self.session_view()),
            "session.restart" => {
                self.start(events);
                Ok(json!({}))
            }
            "setup.open" => {
                self.set_up(events);
                Ok(json!({}))
            }
            "app.front" => {
                if let Some(web) = self.windows.get(&page) {
                    web.front();
                }
                Ok(json!({}))
            }
            // As if the user had typed it.
            "history.again" => match (request.text("text"), &self.session) {
                (Some(text), Some(running)) => {
                    running.session.says(text);
                    Ok(json!({}))
                }
                _ => Err(bridge::Refused::failed(say!("page.no_session"))),
            },
            "setup.finish" => {
                let done = self.services.pages.finish_setup();
                if done.is_ok() {
                    // The window goes with it, and nobody waits for the answer.
                    self.close(events, Page::Setup, flow);
                    // The first task, as if it had been typed.
                    if let (Some(task), Some(running)) = (request.text("task"), &self.session) {
                        running.session.says(task);
                    }
                    return;
                }
                done
            }
            "setup.greet" => self
                .greets(events)
                .map(|()| json!({}))
                .map_err(bridge::Refused::failed),
            "app.relaunch" => match again::<S>() {
                Ok(()) => {
                    *flow = ControlFlow::Exit;
                    return;
                }
                Err(why) => Err(bridge::Refused::failed(why)),
            },
            method if method.starts_with("card.") => self.card_asked(events, &request),
            method if method.starts_with("live.") => self.live_asked(&request),
            "cursor.ready" => Ok(json!({})),
            method if method.starts_with("avatar.") => self.figure_asked(events, &request),
            "settings.set"
                if request.text("name") == Some("terminal_answers")
                    && request.params.get("value") == Some(&Value::Bool(true))
                    && self.is_at_work() =>
            {
                Err(bridge::Refused::invalid(say!("mcp.at_work")))
            }
            "configuration.import" if self.is_at_work() => {
                Err(bridge::Refused::failed(say!("carried.at_work")))
            }
            // The click may be the agent's own, and only the user says what is remembered of them.
            "memory.add" | "memory.set" if self.busy() == Some("task") => {
                Err(bridge::Refused::failed(say!("page.memory_at_work")))
            }
            _ => {
                let asks = self.windows.get(&page).map(PageWindow::window);
                let send = self.tell.clone();
                let then = move |request: &Request, answer: bridge::Answer| {
                    let sets = ["settings.set", "settings.reset"].contains(&&*request.method);
                    let sets = request.text("name").filter(|_| sets && answer.is_ok());
                    let of_programs = programs::SETTINGS.into_iter().find(|one| sets == Some(one));
                    // What a session that runs follows at once may be another with it too.
                    let all = answer.is_ok() && request.method == "configuration.import";
                    if all {
                        for name in programs::SETTINGS {
                            send(Told::Programs(name));
                        }
                        send(Told::Persistent);
                    }
                    if answer.is_ok() && Pages::changes_session(request) {
                        send(Told::Changed);
                    } else if sets == Some("persistent") {
                        send(Told::Persistent);
                    } else if let Some(name) = of_programs.filter(|_| answer.is_ok()) {
                        send(Told::Programs(name));
                    }
                    let speaks = all
                        || sets == Some("language")
                        || answer.is_ok() && request.method == "config.setLanguage";
                    let script = bridge::receive(&request.answered(answer));
                    send(Told::Script(page, script));
                    if speaks {
                        send(Told::Speaks);
                    }
                };
                return self.queue.ask(request, asks, Box::new(then));
            }
        };
        let script = bridge::receive(&request.answered(answer));
        if let Some(web) = self.windows.get(&page) {
            web.run(&script);
        }
        if ["card.ready", "cursor.ready", "avatar.ready"].contains(&request.method.as_str()) {
            self.ready.push(page);
            for script in self.waiting.remove(&page).unwrap_or_default() {
                self.script(page, script);
            }
        }
    }

    // The session.

    /// Starts one with the configuration as it is now, in place of the one that runs.
    fn start(&mut self, events: &Events) {
        self.renewal.applied();
        let left = self.session.as_ref().and_then(|one| one.live.left());
        self.end();
        if self.windows.contains_key(&Page::Setup) {
            return;
        }
        self.speaks();
        self.problem = self.try_start(events).err();
        if self.problem.is_some() {
            self.end();
        }
        self.look();
        self.menu_stands();
        let turns_on = std::mem::take(&mut self.live_at_start);
        if let Some(running) = &mut self.session {
            match left {
                Some(left) => running.live.go_on(left),
                None if turns_on => running.live.toggle(),
                None => {}
            }
        }
    }

    fn try_start(&mut self, events: &Events) -> Result<(), Problem> {
        let pages = &self.services.pages;
        let config = pages.folder.read()?;
        fill_keys(&config, &*self.home.keys)?;
        if let Some(lacking) = pages.lacks(&config).map_err(|refused| refused.message)? {
            let repair = match lacking.sign_in {
                true => Repair::SignIn,
                false => Repair::SaveKey,
            };
            let words = lacking.words;
            return Err(Problem { words, repair });
        }
        self.bindings = hotkeys(&config)?;
        let mut overlay = self.new_overlay(&config, None);
        let stands = overlay.stands(self.now_us());
        self.bubbles = avatar::bubbles(&config);
        self.presses = Presses::new(
            text(&config, "/voice/talk")
                .and_then(Mode::read)
                .unwrap_or_default(),
        );
        // Before the session: the first thing it tells is for them.
        self.open(events, Page::Card, "")?;
        if stands.cursor.glow != Glow::None {
            self.open(events, Page::Cursor, "")?.pass_clicks(true);
        }
        if S::HAS_FIGURE {
            self.open(events, Page::Avatar, "")?;
        }
        if self.small.is_none() {
            let send = self.tell.clone();
            self.small = S::Small::new(move |did| send(Told::Small(did)));
        }
        self.overlay = Some(overlay);
        self.place = self.display.and_then(S::place);
        self.tells(Happens::Display(self.place));
        self.tells_card_of_figure();
        self.keys = Some(HotKeys::register(&self.bindings)?);
        self.services.speech.prepare(&config);

        let (number, send) = (self.number, self.tell.clone());
        let face = Arc::new(Screen {
            tell: Arc::new(move |shown| {
                send(Told::Shown(number, shown));
            }),
            has_pointer: S::has_pointer,
        });
        let (options, wrong) = S::options(&config, "app", &self.bindings);
        let machine = S::machine(&config, &self.bindings);
        let core = AppConfig::of(config.clone(), &self.home.folder.config())?.of_the_user();
        let secrets: Option<Arc<dyn SecretStore>> = Some(self.home.sign_in.clone());
        let core = |hello, sink| Embedded::start(core, secrets, hello, 1, sink);
        let session = Arc::new(Session::start(core, machine, options, face)?);
        let talks = self.services.pages.talks();
        let talks = talks.map_err(|refused| refused.message)?;
        let before = config["voice"]["live"]["speak"] != false;
        let aloud = talks.speaks.unwrap_or(before);
        let around = Rc::new(Around {
            tell: self.tell.clone(),
            number,
            services: self.services.clone(),
            ears: self.home.ears.clone(),
            talks,
            why_not: RefCell::default(),
        });
        let live = Live::new(
            self.home.ears.open(aloud),
            session.core(),
            around.clone(),
            aloud,
        );
        let mut running = Running {
            live,
            around,
            lack: None,
            session: session.clone(),
            watch: None,
            in_use: self.services.pages.in_use(&config),
            config,
            stands: None,
        };
        let unseen = session.clone();
        let here = session.here();
        running.watch = Some(S::watch(
            Box::new(self.person(session)),
            Box::new(move |why| unseen.input_unseen(why)),
        )?);
        drop(here);
        let records = running.config["records_dir"]
            .as_str()
            .map(|_| running.session.records_file());
        *self
            .services
            .pages
            .written
            .lock()
            .expect("no holder panics") = records.flatten();
        self.session = Some(running);
        self.lets_programs_in(&programs::SETTINGS);
        self.unread = self.home.folder.says_unread();
        if let Some(why) = wrong {
            self.notify(&say!("start.ask_first_unused", why = why).shown());
        }
        Ok(())
    }

    /// What is done with the person's own input, on the thread that hears of it.
    fn person(&self, session: Arc<Session>) -> impl Fn(Input) + Send + use<S> {
        let (tell, listens) = (self.tell.clone(), self.listens.clone());
        let (pressed, begun) = (self.pressed_ms.clone(), self.begun);
        let (seen, arrow) = (self.question_seen.clone(), self.arrow.clone());
        // It opens the task's steps and nothing else: no taking back of the mouse.
        let on_arrow = move || {
            let arrow = *arrow.lock().expect("no holder panics");
            arrow.is_some_and(|arrow| arrow.holds(S::mouse().at))
        };
        move |input| {
            match &input {
                Input::Button { down: true } | Input::Move { dragging: true } if on_arrow() => {
                    return;
                }
                Input::Button { down: true } => {
                    pressed.store(begun.elapsed().as_millis() as u64, Ordering::Release);
                    tell(Told::Pressed(Instant::now()));
                }
                Input::Key {
                    name,
                    down: true,
                    repeat: false,
                    ..
                } => {
                    if name == "esc" && listens.load(Ordering::Acquire) {
                        tell(Told::Escape);
                    }
                    // Nobody can answer what is not on the screen.
                    if session.is_asking()
                        && seen.load(Ordering::Acquire)
                        && let Some(yes) = person::answer(&input, &answers())
                    {
                        return session.answer(yes);
                    }
                }
                _ => {}
            }
            session.person(&input);
        }
    }

    /// Stops the session that runs, with what is on the screen for it.
    fn end(&mut self) {
        let _ = self.voice.send(Ask::Cancel);
        // What it still tells on its way out is about nothing any more.
        self.number += 1;
        self.session = None;
        self.overlay = None;
        self.stands = None;
        self.figure_passes = None;
        self.is_driven = false;
        self.keys = None;
        self.glow = None;
        self.live_is_on = false;
        self.asked = Asked::default();
        self.question_seen.store(false, Ordering::Release);
        *self.arrow.lock().expect("no holder panics") = None;
        self.writing = false;
        self.held = None;
        self.utterance = Utterance::default();
        self.listens.store(false, Ordering::Release);
        self.asks_live = None;
        self.windows.remove(&Page::Live);
        if let Some(tray) = &self.tray {
            tray.live(None);
        }
        if let Some(small) = &mut self.small {
            small.close();
            small.buttons(&Buttons::default(), 1.0);
        }
        // Their steps are the session's: a new one begins with pages that know of none.
        for page in Page::SMALL {
            self.windows.remove(&page);
            self.waiting.remove(&page);
        }
        self.ready.clear();
        self.menu_stands();
    }

    fn menu_stands(&mut self) {
        let running = self.session.as_ref();
        let stands = running.and_then(|running| running.stands.as_ref());
        let stands = tray::Stands {
            repair: self.problem.as_ref().map(|problem| problem.repair),
            update: self.services.updates.update().map(|update| update.version),
            at_work: stands.is_some_and(|stands| !stands.idle),
            persistent: stands.map(|stands| stands.persistent.clone()),
            live: running.map(|running| LiveStands {
                on: running.live.mark().is_on(),
                lack: running.lack.clone(),
            }),
            figure: self.figure_is_hidden().map(|hidden| !hidden),
        };
        if let Some(tray) = &mut self.tray {
            tray.session::<S>(&stands, &self.bindings);
        }
    }

    /// Whether Live could be turned on now: a key may be there since, or a microphone gone. Where
    /// the user is about to read it, for it asks the system.
    fn look(&mut self) {
        self.looked = Instant::now();
        if let Some(running) = &mut self.session {
            running.lack = running.around.lack();
        }
    }

    /// What a new session would end: a task under way, as the core says, or one the user is saying
    /// or typing; or what is being said in Live.
    fn busy(&self) -> Option<&'static str> {
        let stands = self.session.as_ref().and_then(|one| one.stands.as_ref());
        let types = self.small.as_ref().is_some_and(SmallWindows::is_open);
        let task = stands.is_some_and(|stands| !stands.idle)
            || types
            || self.writing
            || self.listens.load(Ordering::Acquire);
        if task {
            return Some("task");
        }
        let live = self.session.as_ref().map(|running| &running.live);
        live.is_some_and(Live::holds_a_change).then_some("live")
    }

    /// `session.get`.
    pub fn session_view(&self) -> Value {
        let running = self.session.as_ref();
        let keys = self.keys.as_ref();
        let busy = self.busy();
        let live = running.map(|running| {
            let mark = running.live.mark();
            let why = running.lack.as_ref().filter(|_| !mark.is_on());
            json!({
                "on": mark.is_on(),
                "words": mark.words().shown(),
                "why_not": why.map(|lack| lack.words.shown()),
            })
        });
        let problem = self.problem.as_ref().map(|problem| &problem.words);
        let beside = self.not_served.as_ref().or(self.unread.as_ref());
        json!({
            "running": self.session.is_some(),
            "problem": problem.or(beside).map(Wording::shown),
            "unregistered": keys.map_or(&[][..], |keys| &keys.held_by_others),
            "waiting": busy.filter(|_| self.renewal.waits(true)),
            "standing": running.and_then(|running| Some(running.stands.clone()?.shown())),
            "in_use": running.map(|running| &running.in_use),
            "live": live,
        })
    }

    fn shown(&mut self, events: &Events, shown: Shown) {
        match shown {
            Shown::Display(id) => {
                self.display = Some(id);
                self.looks_at_display();
                // The one that Settings names may have been unplugged.
                self.send(Page::Settings, "settings.changed", json!({}));
            }
            Shown::Show(show) => {
                if let Some(said) = show.text {
                    self.says(&said.id, &said.text.shown(), said.append);
                }
            }
            Shown::Live(command) => {
                if let Some(running) = &mut self.session {
                    match command {
                        // A client's `live`.
                        ShellCommand::LiveSwitch {
                            on,
                            microphone,
                            speaker,
                            by_client,
                        } => {
                            let uses = Uses {
                                microphone,
                                speaker,
                                by_client,
                            };
                            running.live.turn(on, uses);
                        }
                        command => running.live.take(command),
                    }
                }
            }
            Shown::Question(question) => {
                let asks = question.is_some();
                self.asked = Asked {
                    _keys: question.as_ref().and_then(|_| S::hold_answers()),
                    question: question.map(|question| (question, Instant::now())),
                    pressed: false,
                };
                self.shows_question();
                self.tells(Happens::Question(asks));
            }
            Shown::Step(step) => {
                self.tells(Happens::Step((&*step).into()));
                let page = self.page();
                if let Some(page) = &page {
                    self.send(Page::Cursor, "cursor.progress", page.step(&step));
                }
                // What is no task leaves the last one's result where it is.
                let task = self.stands.as_ref().and_then(|stands| stands.card.task);
                if task == Some(step.task) {
                    let step = step.shown();
                    self.send(Page::Card, "card.progress", json!(step));
                    if let Some(page) = &page {
                        self.send(Page::Avatar, "avatar.progress", page.step(&step));
                    }
                }
            }
            Shown::Driver(name) => {
                self.send(Page::Card, "card.driver", json!({"name": name}));
                self.is_driven = name.is_some();
                self.tells(Happens::Driver(self.is_driven));
            }
            Shown::Stands(stands) => {
                self.tells_standing((*stands).clone());
                let Some(running) = &mut self.session else {
                    return;
                };
                let why_not = stands.live.why_not.clone();
                running.around.why_not.replace(why_not);
                let was = running.stands.replace(*stands);
                let menu = |stands: &Standing| (stands.idle, stands.persistent.clone());
                if was.as_ref().map(menu) != running.stands.as_ref().map(menu) {
                    self.menu_stands();
                }
            }
            Shown::Ended(error) => {
                self.end();
                let why = match error {
                    Some(why) => say!("start.ended_as", why = why),
                    None => say!("start.ended"),
                };
                self.problem = Some(why.into());
                self.menu_stands();
                self.settings(events, "general");
            }
        }
    }

    /// The question on the card, or that there is none, with the time that is left for it.
    fn shows_question(&mut self) {
        let [yes, no] = answers();
        let question = self.asked.question.as_ref().map(|(question, since)| {
            let whole = Duration::from_millis(question.timeout_ms.into());
            json!({
                "text": question.text.shown(),
                "about": question.about,
                "timeout_ms": whole.saturating_sub(since.elapsed()).as_millis() as u64,
                "allow_key": yes.shown(),
                "deny_key": no.shown(),
                "folder": question.folder,
            })
        });
        self.send(Page::Card, "card.question", json!(question));
    }

    // Live.

    fn live_shows(&mut self, shows: Shows) {
        match shows {
            Shows::Mark(mark) => {
                let on = mark.is_on();
                if let Some(running) = &self.session {
                    running.session.open(|open| open.live = on);
                }
                self.tells(Happens::Live(mark.state));
                if std::mem::replace(&mut self.live_is_on, on) != on {
                    self.send(Page::Cursor, "cursor.live", json!({"on": on}));
                }
                self.figure_live(&mark);
                self.shows_live_state();
                if let Some(why) = mark.reason.as_ref().filter(|_| self.card_shows_live()) {
                    self.notify(&why.shown());
                }
                if let Some(tray) = &self.tray {
                    let cost = mark.cost_usd.map(|cost| format!(", ${cost:.2}"));
                    let words = (mark.state != LivePhase::Off).then(|| mark.words().shown());
                    let words = words.map(|words| words + &cost.unwrap_or_default());
                    tray.live(words.as_deref());
                }
                self.menu_stands();
            }
            Shows::Words { who, id, text } => {
                let told = json!({"who": who, "id": id, "text": text});
                self.send(Page::Avatar, "avatar.live.words", told);
                if who == Speaker::Agent && self.card_shows_live() {
                    self.says(&format!("live-{id}"), &text, true);
                }
            }
            Shows::Say(words) => self.notify(&words.shown()),
            Shows::Did(note) => self.live_action(&note),
        }
    }

    /// Live's state on the card's line, which is there for it: where no figure wears it.
    fn shows_live_state(&mut self) {
        let mark = self.session.as_ref().map(|running| running.live.mark());
        let mark = mark.filter(|mark| mark.state != LivePhase::Off && self.card_shows_live());
        let words = mark.map(|mark| mark.words());
        self.send(Page::Card, "card.live", json!({"words": words}));
    }

    /// Shows what Live sends, to whom, and what it may cost, in the middle of the display.
    fn ask_live(&mut self, events: &Events) {
        match self.open(events, Page::Live, "") {
            // It has its place once the page has said how tall it is.
            Ok(_) => self.asks_live = Some(Instant::now()),
            Err(why) => {
                self.notify(&why.shown());
                if let Some(running) = &mut self.session {
                    running.live.answered(false);
                }
            }
        }
    }

    fn live_asked(&mut self, request: &Request) -> bridge::Answer {
        let Some(running) = &mut self.session else {
            return Err(bridge::Refused::failed(say!("page.no_session")));
        };
        match request.method.as_str() {
            "live.ready" => return Ok(running.around.sheet()),
            "live.size" => {
                let height = request.params.get("height").and_then(Value::as_f64);
                if let (Some(height), Some(place)) = (height, &self.place)
                    && let Some(web) = self.windows.get(&Page::Live)
                {
                    web.stands(Some(&overlay::sheet(place, height)));
                }
            }
            "live.answer" => {
                let yes = request.params.get("yes") == Some(&Value::Bool(true));
                let read = self.asks_live.is_some_and(|since| since.elapsed() >= READ);
                let last = Duration::from_millis(self.pressed_ms.load(Ordering::Acquire));
                let by_hand = self.begun.elapsed().saturating_sub(last) < PRESS;
                // A yes that the mouse itself did not make is none: the sheet stays.
                if self.asks_live.is_some() && (!yes || read && by_hand) {
                    self.asks_live = None;
                    self.windows.remove(&Page::Live);
                    running.live.answered(yes);
                }
            }
            // The switch in Settings.
            "live.turn" => {
                let on = request.params.get("on").and_then(Value::as_bool);
                let on = on.ok_or_else(|| bridge::Refused::invalid("On, or off?"))?;
                if on != running.live.mark().is_on() {
                    running.live.toggle();
                }
            }
            other => return Err(bridge::Refused::unknown(other)),
        }
        Ok(json!({}))
    }

    // The card.

    fn card_asked(&mut self, events: &Events, request: &Request) -> bridge::Answer {
        let yes = |name: &str| request.params.get(name) == Some(&Value::Bool(true));
        match request.method.as_str() {
            "card.ready" => {
                let key = |name: HotkeyName| self.key(name);
                let config = self.session.as_ref().map(|running| &running.config);
                let on = |name: &str| {
                    config.is_some_and(|config| config["appearance"][name].as_bool() == Some(true))
                };
                let idle = self.stands.as_ref();
                let idle = idle.is_none_or(|stands| stands.card.has_bar);
                let text = config.and_then(|config| config["appearance"]["text"].as_str());
                return Ok(json!({
                    "view_key": key(HotkeyName::Card),
                    "expanded": on("card_expanded"),
                    "time": on("card_time"),
                    "text": text.unwrap_or("medium"),
                    "idle": idle,
                    "start_key": key(HotkeyName::Start),
                }));
            }
            "card.input" => self.pressed(HotkeyName::Start, KeyPhase::Down),
            "card.press" => {
                let last = Duration::from_millis(self.pressed_ms.load(Ordering::Acquire));
                self.asked.pressed = self.begun.elapsed().saturating_sub(last) < PRESS;
            }
            "card.answer" => {
                let pressed = std::mem::take(&mut self.asked.pressed);
                let read = self.asked.question.as_ref();
                let read = read.is_some_and(|(_, since)| since.elapsed() >= READ);
                if let Some(running) = &self.session
                    && (!yes("yes") || pressed && read)
                {
                    match yes("whole_task") {
                        true => running.session.agree_for_task(),
                        false => running.session.answer(yes("yes")),
                    }
                }
            }
            "card.folder" => {
                let now = self.asked.question.as_ref();
                let now = now.and_then(|(question, _)| question.folder.as_deref());
                let session = self.session.as_ref().map(|running| running.session.clone());
                // Only a question about work in a folder comes again.
                if let (Some(from), Some(session)) = (now.map(at_home), session)
                    && let Some(id) = session.set_question_aside()
                {
                    let over = self.windows.get(&Page::Card).map(PageWindow::window);
                    std::thread::spawn(move || {
                        let _here = session.here();
                        let chosen = S::choose_folder(over, &from).unwrap_or_else(|why| {
                            eprintln!("choosing a folder: {why}");
                            None
                        });
                        let chosen = chosen.map(|folder| folder.display().to_string());
                        session.question_folder(id, chosen);
                    });
                }
            }
            "card.again" => {
                if let (Some(text), Some(running)) = (request.text("text"), &self.session) {
                    running.session.says(text);
                }
            }
            "card.pause" => {
                let answer = match request.text("answer") {
                    Some("continue") => PauseAnswer::Continue,
                    Some("end") => PauseAnswer::End,
                    _ => return Err(bridge::Refused::invalid("Continue, or end?")),
                };
                let pause = request.params.get("pause").and_then(Value::as_u64);
                let pause = pause.ok_or_else(|| bridge::Refused::invalid("Which pause?"))?;
                if let Some(running) = &self.session {
                    running.session.answer_pause(pause, answer);
                }
            }
            "card.policy" => {
                let answer: Result<PolicyAnswer, _> =
                    serde_json::from_value(request.params["answer"].clone());
                let answer = answer.map_err(|_| bridge::Refused::invalid("Yes, or no?"))?;
                let question = request.params.get("question").and_then(Value::as_u64);
                let question =
                    question.ok_or_else(|| bridge::Refused::invalid("Which question?"))?;
                if let Some(running) = &self.session {
                    let policy = request.text("policy").map(String::from);
                    running.session.answer_policy(question, answer, policy);
                }
                if answer == PolicyAnswer::Never {
                    self.keep("memory_ask", json!(false));
                }
            }
            "card.size" => {
                let side = |name: &str| request.params.get(name).and_then(Value::as_f64);
                let size = [side("width"), side("height")].map(Option::unwrap_or_default);
                self.tells(Happens::CardSize(size));
            }
            "card.close" => self.tells(Happens::Closed),
            "card.history" => self.settings(events, "history"),
            "card.avatar.show" => self.hides_figure(false),
            "card.models" => self.settings(events, "models"),
            other => return Err(bridge::Refused::unknown(other)),
        }
        Ok(json!({}))
    }

    /// Keeps a setting the user changed outside Settings, which reads the file again.
    fn keep(&mut self, name: &str, value: Value) {
        let params = json!({"name": name, "value": value});
        let text = json!({"id": 0, "method": "settings.set", "params": params});
        let request = Request::read(&text.to_string()).expect("it was made here");
        let send = self.tell.clone();
        let then = move |_: &Request, answer: bridge::Answer| {
            if answer.is_ok() {
                let changed = bridge::receive(&bridge::event("settings.changed", json!({})));
                send(Told::Script(Page::Settings, changed));
            }
        };
        self.queue.ask(request, None, Box::new(then));
    }

    fn key(&self, name: HotkeyName) -> Option<String> {
        let one = self.bindings.iter().find(|one| one.name == name)?;
        Some(ordered(&one.combo.written()))
    }

    /// A text that comes in pieces, each with its id, on the card's line.
    fn says(&mut self, id: &str, text: &str, more: bool) {
        let overlay = self.overlay.as_mut();
        if let Some(line) = overlay.and_then(|overlay| overlay.line(id, text, more)) {
            self.send(Page::Card, "card.notice", json!({"text": line}));
        }
    }

    /// The app's own words.
    fn notify(&mut self, words: &str) {
        self.says("app", words, false);
    }

    // The small windows.

    /// `beside`: the frame of the setup's window, which the figure comes in beside.
    fn new_overlay(&self, config: &Value, beside: Option<Rect>) -> Overlay {
        let put = std::fs::read(self.home.folder.at(AppFile::AvatarPlace)).ok();
        let put = put.and_then(|put| serde_json::from_slice(&put).ok());
        Overlay::new(&Setup {
            appearance: config["appearance"].clone(),
            put: put.unwrap_or_default(),
            figure: S::HAS_FIGURE.then_some(Window::Whole),
            column: false,
            double_click_us: S::mouse().double_click.as_micros() as Micros,
            beside,
        })
    }

    /// The clock of [`Overlay`]'s times.
    fn now_us(&self) -> Micros {
        self.begun.elapsed().as_micros() as Micros
    }

    /// Something happened that they may go by: each is put where it stands since.
    fn tells(&mut self, happens: Happens) {
        let now = self.now_us();
        if let Some(overlay) = &mut self.overlay {
            let stands = overlay.tell(happens, now);
            self.arrange(stands);
            self.figure_looks();
        }
    }

    /// The display may be another one, or as large as another.
    fn looks_at_display(&mut self) {
        self.place = self.display.and_then(S::place);
        self.tells(Happens::Display(self.place));
    }

    fn arrange(&mut self, stands: Stands) {
        let scale = self.place.map_or(1.0, |place| place.scale);
        let before = self.stands.replace(stands.clone());
        let before = before.as_ref();
        let Stands { card, cursor, .. } = &stands;
        self.question_seen
            .store(card.question_is_seen, Ordering::Release);
        if let Some(running) = &self.session {
            let answers = card.takes_answers;
            running.session.open(|open| open.paused = answers);
        }
        if let Some(web) = self.windows.get(&Page::Card) {
            web.stands(card.at.as_ref());
            web.pass_clicks(card.passes_clicks);
        }
        *self.arrow.lock().expect("no holder panics") = stands.buttons.arrow;
        if let Some(small) = &mut self.small {
            small.buttons(&stands.buttons, scale);
            if let Some(field) = &stands.field {
                small.open(&field.at, scale, field.answers);
            }
        }
        let figure = stands.figure.at;
        if before.is_none_or(|before| before.figure.at != figure)
            && let Some(web) = self.windows.get(&Page::Avatar)
        {
            // Off the screen its page draws nothing.
            let _ = web.view().set_visible(figure.is_some());
            web.stands(figure.as_ref());
        }
        let glow = cursor.glow;
        if before.is_none_or(|before| before.cursor.glow != glow) {
            self.glow = (glow == Glow::Small).then(S::glow).flatten();
            self.pointer = [f64::NAN; 2];
        }
        if before.is_none_or(|before| before.cursor != *cursor)
            && let Some(web) = self.windows.get(&Page::Cursor)
        {
            web.stands(cursor.at.as_ref());
            if let (Some(page), Some(home), Glow::Big) = (self.page(), cursor.home, glow) {
                self.send(Page::Cursor, "cursor.place", page.place(home));
            }
        }
    }

    /// The places of the big cursor's page.
    fn page(&self) -> Option<cursor::Page> {
        let place = self.place?;
        Some(cursor::Page {
            origin: [place.whole.x, place.whole.y],
            scale: place.scale,
        })
    }

    // The keys, the text field and the voice.

    fn pressed(&mut self, name: HotkeyName, phase: KeyPhase) {
        if name == HotkeyName::Talk {
            return self.talk(By::Key, phase);
        }
        let Some(running) = &self.session else {
            return;
        };
        running.session.hotkey(name, phase);
        match (name, phase) {
            (HotkeyName::Start, KeyPhase::Down) => {
                self.tells(Happens::Field(true));
                let is_open = self.small.as_ref().is_some_and(SmallWindows::is_open);
                if let Some(running) = &self.session {
                    running.session.open(|open| open.own_box = is_open);
                }
            }
            (HotkeyName::Card, KeyPhase::Down) => self.send(Page::Card, "card.view", json!({})),
            // The core does what Stop does.
            _ => {}
        }
    }

    /// A press of Talk or its release: in the records it is the talk key's, whatever it was made on.
    fn talk(&mut self, by: By, phase: KeyPhase) {
        let Some(running) = &self.session else {
            return;
        };
        let (session, mark) = (running.session.clone(), running.live.mark());
        let muted = mark.is_on().then_some(mark.muted);
        session.hotkey(HotkeyName::Talk, phase);
        let change = match phase {
            KeyPhase::Down => self.presses.down(by, session.now_us(), muted),
            KeyPhase::Up => self.presses.up(by, session.now_us()),
        };
        self.talks(&session, change);
    }

    fn talks(&mut self, session: &Session, change: Option<Change>) {
        match change {
            Some(Change::Begin) => {
                if let Some(event) = self.utterance.pressed() {
                    session.send(event);
                }
                self.held = Some(Instant::now());
                self.listens(true);
                let _ = self.voice.send(Ask::Begin);
            }
            Some(Change::End) => self.spoken(),
            Some(change @ (Change::Mute | Change::Unmute)) => {
                if let Some(running) = &mut self.session {
                    running.live.mute(change == Change::Mute);
                }
            }
            None => {}
        }
    }

    fn listens(&mut self, listens: bool) {
        self.listens.store(listens, Ordering::Release);
        if let Some(running) = &self.session {
            running.session.open(|open| open.listening = listens);
        }
        self.talk_sign();
    }

    /// The user is done: their words are written down.
    fn spoken(&mut self) {
        self.writing = true;
        self.held = None;
        self.listens(false);
        let _ = self.voice.send(Ask::End);
    }

    fn talk_state(&self) -> &'static str {
        match (self.listens.load(Ordering::Acquire), self.writing) {
            (true, _) => "listening",
            (false, true) => "writing",
            (false, false) => "off",
        }
    }

    /// On the figure's Talk bubble while it is on the screen, else on the card's line.
    fn talk_sign(&mut self) {
        let state = self.talk_state();
        // Before the page shows it: a click on the Talk bubble must reach it at once.
        self.tells(Happens::Talk(state != "off"));
        let now = self
            .session
            .as_ref()
            .map(|running| running.session.now_us());
        let held = state == "listening" && now.is_some_and(|now| self.presses.holding(now));
        let sign = json!({"state": state, "held": held});
        let stands = self.stands.as_ref();
        let on_card = match stands.is_some_and(|stands| stands.card.shows_talk) {
            true => sign.clone(),
            false => json!({"state": "off", "held": false}),
        };
        self.send(Page::Avatar, "avatar.listening", sign);
        self.send(Page::Card, "card.listening", on_card);
    }

    fn heard(&mut self, heard: &Heard) {
        if let Heard::Changed(why) = heard {
            return self.notify(&why.shown());
        }
        let Some(running) = &self.session else { return };
        if let Some(event) = self.utterance.heard(heard) {
            running.session.send(event);
        }
        self.presses.ended();
        // The words of the press before one that was refused are still being written down.
        self.writing &= matches!(heard, Heard::Refused(_));
        self.held = None;
        self.listens(false);
        if let Heard::Nothing(why) | Heard::Refused(why) = heard
            && !why.is_empty()
        {
            self.notify(&why.shown());
        }
    }

    fn typed(&mut self, text: Option<String>) {
        let Some(small) = self.small.as_mut().filter(|small| small.is_open()) else {
            return;
        };
        small.close();
        self.tells(Happens::Field(false));
        let Some(running) = &self.session else {
            return;
        };
        running.session.open(|open| open.own_box = false);
        if let Some(text) = text {
            running.session.says(&text);
        }
    }

    /// What the menu's Persistent does: at once, and kept in the configuration.
    fn switch_persistent(&mut self) {
        let Some(running) = &self.session else { return };
        let stands = running.stands.as_ref();
        let on = !stands.is_some_and(|stands| stands.persistent.on);
        running.session.turn_persistent(on);
        self.keep("persistent", json!(on));
    }

    /// The Stop button and the menu's Stop. The user's words that are being recorded go nowhere, and
    /// where they are all there is to stop, nothing else is stopped.
    fn stop(&self) {
        let _ = self.voice.send(Ask::Cancel);
        if let (Some(running), Some(stands)) = (&self.session, &self.stands)
            && stands.stop_ends_work
        {
            running.session.stop_button();
        }
    }

    /// The card never keeps the keyboard. Its window asks for none, but a click on it gives the
    /// page's own window the front, and the program that the agent works in has lost it.
    fn gives_front_back(&mut self) {
        let Some(front) = S::front() else { return };
        let is = |page: &Page| {
            let web = self.windows.get(page);
            web.is_some_and(|web| web.window() == front)
        };
        if ![Page::Card, Page::Cursor, Page::Avatar, Page::Live]
            .iter()
            .any(is)
        {
            // Neither do the text field and the Stop button stay.
            if !S::is_own(front) || [Page::Setup, Page::Settings].iter().any(is) {
                self.before = Some(front);
            }
        } else if let Some(before) = self.before.filter(|_| !S::mouse().is_pressed) {
            S::raise(before);
        }
    }

    // Time.

    /// What is due now, and when to look again.
    pub fn tick(&mut self, events: &Events) -> Instant {
        let now = Instant::now();
        if self.renewal.is_due(now, self.busy().is_some()) {
            self.start(events);
        }
        if let Some(running) = &mut self.session {
            running.live.check();
        }
        if self.windows.contains_key(&Page::Settings) && now >= self.looked + LOOK {
            self.look();
            self.menu_stands();
        }
        let hold = Duration::from_micros(HOLD_US + 20_000);
        if self
            .held
            .is_some_and(|since| now.duration_since(since) >= hold)
        {
            self.held = None;
            self.talk_sign();
        }
        // Another size of the display, or another place among the others, is told to nobody: the core
        // goes on with the same one.
        if now >= self.placed + LOOK {
            self.placed = now;
            if self.display.and_then(S::place) != self.place {
                self.looks_at_display();
            }
        }
        let at_us = self.now_us();
        let until = |stands: &Option<Stands>| stands.as_ref().and_then(|stands| stands.until_us);
        if until(&self.stands).is_some_and(|until| at_us >= until)
            && let Some(overlay) = &mut self.overlay
        {
            let stands = overlay.stands(at_us);
            self.arrange(stands);
        }
        let looks = self.figure_looks();
        self.gives_front_back();
        let view = self.session_view();
        if view != self.told {
            self.told = view.clone();
            self.send(Page::Settings, "session.changed", view);
        }
        let updates = &self.services.updates;
        updates.tick(SystemTime::now(), self.busy().is_some());
        let update = updates.view();
        if update != self.told_of_update {
            self.told_of_update = update.clone();
            self.send(Page::Settings, "update.changed", update);
            self.menu_stands();
        }
        let glow = self.stands.as_ref().map(|stands| stands.cursor.glow);
        if glow == Some(Glow::Big) {
            let at = S::mouse().at;
            if let Some(page) = self.page().filter(|_| at != self.pointer) {
                self.pointer = at;
                self.send(Page::Cursor, "cursor.pointer", page.pointer(at));
            }
            return now + FOLLOW;
        }
        let look = looks.unwrap_or(LOOK);
        let next = match self.held {
            Some(since) => now + look.min(hold.saturating_sub(now.duration_since(since))),
            None => now + look,
        };
        let due = until(&self.stands).map(|until| self.begun + Duration::from_micros(until));
        due.map_or(next, |due| next.min(due))
    }
}
