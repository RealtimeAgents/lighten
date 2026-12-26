//! What the app asks of the system it runs on. A shell says it once, in a folder of its own, and hands
//! it to [`crate::run`]; for another system nothing here changes. Who writes one gives, in this order:
//!
//! 1. [`Here`], for a session without the app: with it a task runs from a terminal.
//! 2. The app's start: [`System::begin`], [`System::only`], [`System::program`], [`System::tell`], its
//!    folder and its [`System::icon`]. The icon is beside the clock then, and its menu works.
//! 3. A window with a page in it ([`PageWindow`]): the setup and Settings open, and the card stands on the
//!    display, for which the app asks about the displays, the mouse and the window in front.
//! 4. The small windows on the card ([`SmallWindows`]): a task can be typed and stopped.
//! 5. What Settings and the setup ask only a system: from [`System::login`] to
//!    [`System::sound_settings`].
//! 6. What the app does without at first: [`System::glow`] and [`System::hold_answers`] may be `None`,
//!    [`System::HAS_FIGURE`] and [`System::HAS_LIVE`] false.
//!
//! All places are pixels of the desktop that all displays share.

use std::any::Any;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use ra_protocol::{Display, Point, Rect};
use ra_shell::bridge::Answer;
use ra_shell::here::Here;
use ra_shell::overlay::{Buttons, Place};
use ra_words::Wording;
use serde_json::Value;
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowId};
use tray_icon::menu::Menu;
use tray_icon::{Icon, TrayIcon};
use wry::{WebContext, WebView};

use crate::live::Ears;
use crate::tray::Choice;
use crate::web::{Page, title};

/// How the app is told that the system started it with the user's session: no window opens then.
pub const AT_LOGIN: &str = "--at-login";
/// As long as an app that is about to start again may take to end.
pub const HANDOVER: Duration = Duration::from_secs(15);

/// Something of the system's that lasts until this is dropped.
pub type Held = Box<dyn Any>;

pub trait System: Here {
    /// A window of any program's.
    type Window: Copy + PartialEq + Send;
    type Web: PageWindow<Window = Self::Window>;
    type Small: SmallWindows;

    /// Of the package, or of the workspace in any other build.
    const VERSION: &'static str;
    /// Whether the figure can stand on the screen: its window takes clicks where the figure is, and
    /// lets them through around it.
    const HAS_FIGURE: bool;
    /// Whether Live is there; else the menu has no line for it.
    const HAS_LIVE: bool;
    /// Between a line of the menu and its hot key.
    const BEFORE_KEY: &'static str;

    // The app's start.

    /// Before its first window; or why it cannot start.
    fn begin() -> Result<(), Wording>;
    /// The app runs once, for as long as this is held. None when it runs already: `woken` is told
    /// there what this start asks for. With `after`, the one that runs is ending, and is waited for
    /// ([`HANDOVER`]).
    fn only(after: bool, woken: impl Fn(Option<Choice>) + Send + 'static) -> Option<Held>;
    /// What starts it as the user does.
    fn program() -> Result<Command, String>;
    /// Says why it cannot go on, where none of its own windows can.
    fn tell(why: &Wording);
    /// For what may be thrown away.
    fn local_folder() -> Result<PathBuf, String>;
    /// The user's languages, the one they like best first, as the web writes them.
    fn languages() -> Vec<String>;
    fn icon() -> Result<Icon, String>;

    // The desktop.

    fn displays() -> Vec<Display>;
    /// None once the display is gone.
    fn place(display: u32) -> Option<Place>;
    fn mouse() -> Mouse;
    /// Whether the mouse is over a window of the app's own.
    fn has_pointer() -> bool;
    fn front() -> Option<Self::Window>;
    /// Whether it is one of the app's own.
    fn is_own(window: Self::Window) -> bool;
    /// Brings it to the front with the keyboard.
    fn raise(window: Self::Window);

    // What Settings and the setup ask.

    /// Whether the app starts with the user's session, with [`AT_LOGIN`]: `login.get`, after it was
    /// set so where that is asked too.
    fn login(set: Option<bool>) -> Result<Value, Wording>;
    /// Of those that a page names: `microphone`, `screen_recording`, `accessibility`,
    /// `speech_recognition`.
    fn permission(name: &str) -> Permission;
    /// Opens an address with the program that is for it.
    fn start(address: &str) -> Result<(), String>;
    /// Shows a file in its folder, or a folder.
    fn reveal(path: &Path) -> Result<(), String>;
    /// `apps.choose`, over the window that asks.
    fn choose_app(over: Option<Self::Window>) -> Result<Value, Wording>;
    /// The system's folder picker, over the window that asks, open at `from`; none when the user
    /// cancelled. Not on the thread of the windows: it is there as long as the user looks.
    fn choose_folder(over: Option<Self::Window>, from: &Path) -> Result<Option<PathBuf>, Wording>;
    /// `command.link`: the command `lighten` where the user's terminal finds it.
    fn link() -> Answer;
    /// Why the microphone does not open: there is none, or what the system said.
    fn no_microphone(why: Option<String>) -> Wording;
    /// The microphones there are now, for `voice.microphones`; none where the system does not say.
    fn microphones() -> Vec<Microphone>;
    /// Makes one of them the system's own choice, which is the one that the app opens.
    fn use_microphone(id: &str) -> Result<(), String>;
    /// Opens the system's sound settings.
    fn sound_settings() -> Result<(), String>;

    // What the app does without where it is not there.

    /// The small light by the pointer while the app is on and does no task ([`crate::glow`]).
    fn glow() -> Option<Held>;
    /// Keeps the keys that answer a question from the program in front.
    fn hold_answers() -> Option<Held>;
    /// Opens the icon's menu at the pointer, for the figure.
    fn pops_up(icon: &TrayIcon, menu: &Menu);
    fn ears() -> Arc<dyn Ears>;
}

/// A microphone, as the pages list it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Microphone {
    /// What the system knows it by.
    pub id: String,
    /// What its sound settings call it.
    pub name: String,
    /// It is the one the sound settings choose.
    pub in_use: bool,
}

/// The mouse, as it is now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mouse {
    pub at: Point,
    /// One of its buttons is down: a click that has begun is not over.
    pub is_pressed: bool,
    /// The longest time between the two presses of a double click.
    pub double_click: Duration,
}

/// The displays' names, the main one's first.
pub fn display_names<S: System>() -> Vec<String> {
    let mut all = S::displays();
    all.sort_by_key(|one| !one.main);
    all.into_iter().filter_map(|one| one.name).collect()
}

/// What the user lets the app do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Permission {
    pub is_given: bool,
    /// The page of the system's settings where that is changed, for [`System::start`].
    pub page: Option<&'static str>,
}

/// A window with one of the app's pages in it. The agent's pictures of the screen never have it in
/// them, and those that stand over other programs' windows never take the keyboard.
pub trait PageWindow: Sized {
    /// [`System::Window`].
    type Window;

    /// `fragment` is the part of the page to open at, `hear` gets the text of each message, and the
    /// pages are in `folder` ([`crate::web`]).
    fn open<T>(
        page: Page,
        fragment: &str,
        events: &EventLoopWindowTarget<T>,
        context: &mut WebContext,
        folder: &Path,
        hear: impl Fn(String) + 'static,
    ) -> Result<Self, Wording>;

    fn view(&self) -> &WebView;
    fn frame(&self) -> &Window;
    /// As the rest of the desktop is known.
    fn window(&self) -> Self::Window;

    /// Where it stands now; none while it is off the screen.
    fn stands(&self, at: Option<&Rect>);
    /// Clicks go to what is under it.
    fn pass_clicks(&self, pass: bool);
    /// Brings it to the front with the keyboard.
    fn front(&self);

    fn id(&self) -> WindowId {
        self.frame().id()
    }

    /// The user reads another language from now on.
    fn speaks(&self, page: Page) {
        self.frame().set_title(&title(page));
    }

    /// Runs what the bridge made ([`ra_shell::bridge`]). A page that is gone has nothing to say.
    fn run(&self, script: &str) {
        let _ = self.view().evaluate_script(script);
    }
}

/// What is done in one of the small windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Did {
    Stop,
    /// The arrow beside Stop: the task's steps, or no more of them.
    Arrow,
    /// The task's text; or none, and the field is closed.
    Typed(Option<String>),
}

/// The small windows on the card that are the system's own: its two buttons, which take clicks while
/// the card lets them through, and the task's text field, where every input method works as it does in
/// other programs.
pub trait SmallWindows: Sized {
    /// On the thread with the windows, where `told` is called too.
    fn new(told: impl Fn(Did) + 'static) -> Option<Self>;
    /// The user reads another language from now on.
    fn speaks(&self);
    /// Where the buttons stand now. The arrow is the page's own drawing: over it stands a window that is
    /// not seen.
    fn buttons(&mut self, at: &Buttons, scale: f64);
    /// Whether the text field is.
    fn is_open(&self) -> bool;
    /// Opens the text field with the keyboard in it: for a task, or for an answer to what the agent
    /// asked. One that is open only goes there.
    fn open(&mut self, place: &Rect, scale: f64, answers: bool);
    fn close(&mut self);
}
