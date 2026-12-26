//! What the app (`ra-desktop`) asks of a desktop on X11, each part in the module named after it.

pub mod glow;
pub mod microphones;
pub mod place;
pub mod small;
pub mod sound;
pub mod system;
pub mod web;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use ra_desktop::live::Ears;
use ra_desktop::system::{Held, Microphone, Mouse, Permission, System};
use ra_desktop::tray::Choice;
use ra_protocol::Display;
use ra_shell::bridge::{Answer, Refused};
use ra_shell::overlay::Place;
use ra_words::{Wording, say};
use serde_json::Value;
use tray_icon::menu::Menu;
use tray_icon::{Icon, TrayIcon};

use crate::here::Linux;
use crate::x11::desktop::{self, Window};
use crate::x11::{displays, keyboard};
use crate::{open, settings};

impl System for Linux {
    type Window = Window;
    type Web = web::Web;
    type Small = small::Small;

    const VERSION: &'static str = crate::VERSION;
    /// A window here takes no clicks in one part of it and lets them through in another.
    const HAS_FIGURE: bool = false;
    const HAS_LIVE: bool = false;
    const BEFORE_KEY: &'static str = "   ";

    fn begin() -> Result<(), Wording> {
        system::begin()
    }

    fn only(after: bool, woken: impl Fn(Option<Choice>) + Send + 'static) -> Option<Held> {
        system::Only::new(after, woken).map(|only| Box::new(only) as Held)
    }

    fn program() -> Result<Command, String> {
        system::program().map(Command::new)
    }

    fn tell(why: &Wording) {
        system::tell(why);
    }

    fn local_folder() -> Result<PathBuf, String> {
        settings::local_folder()
    }

    fn languages() -> Vec<String> {
        system::languages()
    }

    fn icon() -> Result<Icon, String> {
        let (pixels, side) = system::icon()?;
        Icon::from_rgba(pixels, side, side).map_err(|error| error.to_string())
    }

    fn displays() -> Vec<Display> {
        displays::all()
    }

    fn place(display: u32) -> Option<Place> {
        place::place(display)
    }

    fn mouse() -> Mouse {
        let (at, is_pressed) = desktop::mouse();
        Mouse {
            at,
            is_pressed,
            double_click: desktop::double_click(),
        }
    }

    fn has_pointer() -> bool {
        Self::is_own(Window::under(desktop::pointer()))
    }

    fn front() -> Option<Window> {
        Window::front()
    }

    fn is_own(window: Window) -> bool {
        window.pid() == desktop::own()
    }

    fn raise(window: Window) {
        open::raise(window);
    }

    fn login(set: Option<bool>) -> Result<Value, Wording> {
        if let Some(on) = set {
            system::set_login(on)?;
        }
        Ok(system::login())
    }

    /// No desktop on X11 keeps a program from any of these, nor has it a page for them.
    fn permission(_: &str) -> Permission {
        Permission {
            is_given: true,
            page: None,
        }
    }

    fn start(address: &str) -> Result<(), String> {
        open::start(address, None)
    }

    fn reveal(path: &Path) -> Result<(), String> {
        system::reveal(path)
    }

    /// The toolkit's picker stands over no window of the app's.
    fn choose_app(_: Option<Window>) -> Result<Value, Wording> {
        system::choose_app()
    }

    fn choose_folder(_: Option<Window>, from: &Path) -> Result<Option<PathBuf>, Wording> {
        system::choose_folder(from)
    }

    /// The package has no such command yet.
    fn link() -> Answer {
        Err(Refused::unknown("command.link"))
    }

    fn no_microphone(why: Option<String>) -> Wording {
        match why {
            Some(why) => say!("sound.not_opened_linux", why = why),
            None => say!("sound.no_microphone_linux"),
        }
    }

    fn microphones() -> Vec<Microphone> {
        microphones::all()
    }

    fn use_microphone(id: &str) -> Result<(), String> {
        microphones::choose(id)
    }

    fn sound_settings() -> Result<(), String> {
        microphones::settings()
    }

    fn glow() -> Option<Held> {
        glow::Glow::show().map(|glow| Box::new(glow) as Held)
    }

    fn hold_answers() -> Option<Held> {
        keyboard::Answers::hold().map(|answers| Box::new(answers) as Held)
    }

    /// Only the figure asks for it.
    fn pops_up(_: &TrayIcon, _: &Menu) {}

    fn ears() -> Arc<dyn Ears> {
        Arc::new(sound::NoDevices)
    }
}
