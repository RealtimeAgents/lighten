//! What a session is given of this computer, its options, and the folder for what may be thrown away.

use std::path::PathBuf;

use ra_protocol::{Grant, Permissions, Platform};
use ra_shell::combo::{Binding, never};
use ra_shell::executor::System;
use ra_shell::frames::Parts;
use ra_shell::privacy::PasswordManagers;
use ra_shell::reading::Reading;
use ra_shell::session::{Machine, Options};
use ra_words::Wording;
use serde_json::Value;
use std::sync::Arc;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

use crate::access::{Eyes, Hands, Reader};
use crate::apps;
use crate::desktop::{self, Desktop};
use crate::input::Mouse;
use crate::keyboard::Keyboard;
use crate::open::Starter;
use crate::{capture, displays, text};

/// `%LOCALAPPDATA%\Lighten`: what may be thrown away.
pub fn local_folder() -> Result<PathBuf, String> {
    // SAFETY: the text the system hands over is freed once it is read.
    let known = unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None).map_err(
            |error| format!("Windows does not say where its folder for local app data is: {error}"),
        )?;
        let text = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        text.map_err(|error| error.to_string())?
    };
    Ok(PathBuf::from(known).join("Lighten"))
}

/// Combinations of the system's that nothing the agent does may press.
const SYSTEM_S: [(&str, &str); 2] = [
    ("command+l", "Win+L locks the computer"),
    (
        "control+option+delete",
        "Windows takes Ctrl+Alt+Delete from the keyboard only",
    ),
];

/// This computer, for a session. With `own`, its hot keys are taken from the keyboard now.
pub fn machine(config: &Value, own: &[Binding]) -> Machine<Hands> {
    let reading = Reading::start(|| Box::new(Reader::new()), desktop::own());
    apps::look_ahead();
    Machine {
        platform: Platform::Windows,
        system: System {
            sink: Box::new(Mouse::default()),
            keys: Arc::new(Keyboard),
            under: Arc::new(Eyes::new()),
            opener: Box::new(Starter),
            controls: Box::new(Hands::new),
            never: never(own, &SYSTEM_S),
        },
        frames: Parts {
            open: Box::new(capture::open),
            desk: Arc::new(Desktop),
            reading: Some(Arc::new(reading)),
            managers: PasswordManagers::read(config),
            controls: Box::new(|_| {}),
        },
        text: Some(Arc::new(text::Windows)),
        page: None,
        // Windows asks nobody before a desktop program may do these.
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
    Options::read(
        config,
        format!("realtime-agent-win {} {shell}", crate::VERSION),
        own,
    )
}
