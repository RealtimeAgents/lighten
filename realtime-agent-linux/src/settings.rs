//! What a session is given of this computer, its options, and the folder for what may be thrown away.

use std::path::PathBuf;
use std::sync::Arc;

use ra_protocol::{Grant, Permissions, Platform};
use ra_shell::combo::{Binding, never};
use ra_shell::executor::System;
use ra_shell::frames::Parts;
use ra_shell::privacy::PasswordManagers;
use ra_shell::reading::Reading;
use ra_shell::session::{Machine, Options};
use ra_words::Wording;
use serde_json::Value;

use crate::access::{Eyes, Hands, Reader};
use crate::open::Starter;
use crate::x11::desktop::{self, Desktop};
use crate::x11::input::Mouse;
use crate::x11::keyboard::Keyboard;
use crate::x11::{capture, displays};

/// `~/.cache/lighten`, or what `$XDG_CACHE_HOME` says: what may be thrown away.
pub fn local_folder() -> Result<PathBuf, String> {
    let set = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
    // The rule for these variables: a path that is not a whole one counts for nothing.
    let folder = set.filter(|path| path.is_absolute());
    let folder = folder.or_else(|| Some(home()?.join(".cache")));
    let folder = folder.ok_or("HOME does not say where the user's folder is")?;
    Ok(folder.join("lighten"))
}

pub fn home() -> Option<PathBuf> {
    std::env::home_dir()
}

/// Combinations of the desktop's that nothing the agent does may press.
const DESKTOP_S: [(&str, &str); 3] = [
    ("command+l", "Super+L locks the computer"),
    ("control+option+l", "Ctrl+Alt+L locks the computer"),
    ("control+option+delete", "Ctrl+Alt+Delete ends the session"),
];

/// This computer, for a session. With `own`, its hot keys are taken from the keyboard now.
pub fn machine(config: &Value, own: &[Binding]) -> Machine<Hands> {
    crate::access::turn_on();
    let reading = Reading::start(|| Box::new(Reader::new()), desktop::own());
    Machine {
        platform: Platform::Linux,
        system: System {
            sink: Box::new(Mouse::guarded()),
            keys: Arc::new(Keyboard),
            under: Arc::new(Eyes::new()),
            opener: Box::new(Starter),
            controls: Box::new(Hands::new),
            never: never(own, &DESKTOP_S),
        },
        frames: Parts {
            open: Box::new(capture::open),
            desk: Arc::new(Desktop),
            reading: Some(Arc::new(reading)),
            managers: PasswordManagers::read(config),
            controls: Box::new(|_| {}),
        },
        // No desktop has a reader of the text in pictures that every program may use.
        text: None,
        page: None,
        // X11 asks nobody before a program does these.
        permissions: Permissions {
            screen_recording: Grant::Granted,
            accessibility: Grant::Granted,
            microphone: Grant::Granted,
        },
        displays: displays::all(),
    }
}

/// The options of a session, and what of the configuration could not be read.
pub fn options(config: &Value, shell: &str, own: &[Binding]) -> (Options, Option<Wording>) {
    let shell = format!("realtime-agent-linux {} {shell}", crate::VERSION);
    Options::read(config, shell, own)
}
