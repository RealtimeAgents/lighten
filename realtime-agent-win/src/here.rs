//! Windows, as the programs around a session ask for it.

use std::sync::Arc;
use std::sync::OnceLock;
use std::time::Duration;

use ra_embed::SecretStore;
use ra_shell::combo::Binding;
use ra_shell::config::{Keys, SignInAmongKeys};
use ra_shell::here::{Heard, Here, Unseen};
use ra_shell::session::{Machine, Options};
use ra_words::Wording;
use serde_json::Value;
use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::core::BOOL;

use crate::access::Hands;
use crate::hooks::{self, Hooks};
use crate::secrets::{CHATGPT, KEYS};
use crate::{displays, settings};

pub struct Windows;

static STOPPED: OnceLock<fn()> = OnceLock::new();

unsafe extern "system" fn stopped(_: u32) -> BOOL {
    if let Some(stopped) = STOPPED.get() {
        stopped();
    }
    true.into()
}

impl Here for Windows {
    type Hands = Hands;
    type Watch = Hooks;

    fn open() -> Result<(), Wording> {
        ra_browser::job::install();
        displays::aware();
        Ok(())
    }

    fn keys() -> Arc<dyn Keys> {
        Arc::new(KEYS)
    }

    fn sign_in() -> Arc<dyn SecretStore> {
        Arc::new(SignInAmongKeys {
            keys: Arc::new(KEYS),
            name: CHATGPT,
        })
    }

    fn machine(config: &Value, own: &[Binding]) -> Machine<Hands> {
        settings::machine(config, own)
    }

    fn options(config: &Value, shell: &str, own: &[Binding]) -> (Options, Option<Wording>) {
        settings::options(config, shell, own)
    }

    fn watch(heard: Heard, unseen: Unseen) -> Result<Hooks, Wording> {
        Hooks::start(heard, unseen)
    }

    fn idle() -> Duration {
        hooks::idle()
    }

    fn on_interrupt(called: fn()) {
        let _ = STOPPED.set(called);
        // SAFETY: the function stays for as long as the program does.
        let _ = unsafe { SetConsoleCtrlHandler(Some(stopped), true) };
    }
}
