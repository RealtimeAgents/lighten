//! What the app (`ra-desktop`) asks of Windows, each part in the module named after it.

pub mod glow;
pub mod link;
pub mod microphones;
pub mod small;
pub mod sound;
pub mod system;
pub mod trial;
pub mod web;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use ra_desktop::live::Ears;
use ra_desktop::system::{Held, Microphone, Mouse, Permission, System};
use ra_desktop::tray::Choice;
use ra_protocol::Display;
use ra_shell::bridge::Answer;
use ra_shell::overlay::Place;
use ra_words::{Wording, say};
use serde_json::Value;
use tray_icon::menu::{ContextMenu, Menu};
use tray_icon::{Icon, TrayIcon};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use crate::desktop::{self, Window};
use crate::here::Windows;
use crate::{displays, open, settings};

/// The icon's number among the program's resources (`resources/app.rc`).
pub const ICON: u16 = 1;

impl System for Windows {
    type Window = Window;
    type Web = web::Web;
    type Small = small::Small;

    const VERSION: &'static str = crate::VERSION;
    const HAS_FIGURE: bool = true;
    const HAS_LIVE: bool = true;
    /// What follows a tab stands at the menu's right side.
    const BEFORE_KEY: &'static str = "\t";

    fn begin() -> Result<(), Wording> {
        displays::aware();
        Ok(())
    }

    fn only(after: bool, woken: impl Fn(Option<Choice>) + Send + 'static) -> Option<Held> {
        system::Only::new(after, woken).map(|only| Box::new(only) as Held)
    }

    fn program() -> Result<Command, String> {
        let program = std::env::current_exe().map_err(|error| error.to_string())?;
        Ok(Command::new(program))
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
        Icon::from_resource(ICON, None).map_err(|error| error.to_string())
    }

    fn displays() -> Vec<Display> {
        displays::all()
    }

    fn place(display: u32) -> Option<Place> {
        displays::place(display)
    }

    fn mouse() -> Mouse {
        Mouse {
            at: desktop::pointer(),
            is_pressed: desktop::is_pressed(),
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

    /// Windows asks nobody before a desktop program may do these, but for the microphone, which has a
    /// switch.
    fn permission(name: &str) -> Permission {
        let (is_given, page) = match name {
            "microphone" => (system::hears(), Some("ms-settings:privacy-microphone")),
            "screen_recording" | "accessibility" | "speech_recognition" => {
                (true, Some("ms-settings:privacy"))
            }
            _ => (false, None),
        };
        Permission { is_given, page }
    }

    fn start(address: &str) -> Result<(), String> {
        open::start(address, None)
    }

    fn reveal(path: &Path) -> Result<(), String> {
        system::reveal(path)
    }

    fn choose_app(over: Option<Window>) -> Result<Value, Wording> {
        system::choose_app(over)
    }

    fn choose_folder(over: Option<Window>, from: &Path) -> Result<Option<PathBuf>, Wording> {
        system::choose_folder(over, from)
    }

    fn link() -> Answer {
        link::link()
    }

    fn no_microphone(why: Option<String>) -> Wording {
        match why {
            Some(why) => say!("sound.not_opened", why = why),
            None => say!("sound.no_microphone_windows"),
        }
    }

    fn microphones() -> Vec<Microphone> {
        microphones::all()
    }

    fn use_microphone(id: &str) -> Result<(), String> {
        microphones::choose(id)
    }

    fn sound_settings() -> Result<(), String> {
        open::start("ms-settings:sound", None)
    }

    fn glow() -> Option<Held> {
        glow::Glow::show().map(|glow| Box::new(glow) as Held)
    }

    /// Nothing keeps them from the program in front here.
    fn hold_answers() -> Option<Held> {
        None
    }

    /// From the queue of messages, for the menu hands them out itself until it closes, and the app
    /// must go on hearing of the keys and the session meanwhile.
    fn pops_up(icon: &TrayIcon, menu: &Menu) {
        NEXT.set(Some((icon.window_handle() as isize, menu.clone())));
        // SAFETY: the timer is this thread's, and ends with its first message.
        unsafe { SetTimer(None, 0, 0, Some(opens)) };
    }

    fn ears() -> Arc<dyn Ears> {
        Arc::new(sound::Own)
    }
}

thread_local! {
    /// The menu that opens at the pointer next, with the window that hears what is chosen.
    static NEXT: RefCell<Option<(isize, Menu)>> = const { RefCell::new(None) };
}

unsafe extern "system" fn opens(_: HWND, _: u32, timer: usize, _: u32) {
    // SAFETY: the timer is this one, and the window is the icon's, which is this thread's own.
    unsafe {
        let _ = KillTimer(None, timer);
        if let Some((window, menu)) = NEXT.take() {
            menu.show_context_menu_for_hwnd(window, None);
        }
    }
}
