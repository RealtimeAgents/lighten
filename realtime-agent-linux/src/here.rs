//! Linux, as the programs around a session ask for it.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use ra_embed::SecretStore;
use ra_shell::combo::Binding;
use ra_shell::config::{Keys, SignInAmongKeys};
use ra_shell::here::{Heard, Here, Unseen};
use ra_shell::session::{Machine, Options};
use ra_words::Wording;
use serde_json::Value;

use crate::access::Hands;
use crate::secrets::{CHATGPT, KEYS};
use crate::x11::person::{self, Watch};
use crate::{settings, x11};

pub struct Linux;

static STOPPED: OnceLock<fn()> = OnceLock::new();

extern "C" fn stopped(_: libc::c_int) {
    if let Some(stopped) = STOPPED.get() {
        stopped();
    }
}

impl Here for Linux {
    type Hands = Hands;
    type Watch = Watch;

    fn open() -> Result<(), Wording> {
        ra_browser::job::install();
        x11::open().map(drop)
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

    fn watch(heard: Heard, unseen: Unseen) -> Result<Watch, Wording> {
        Watch::start(heard, unseen)
    }

    fn idle() -> Duration {
        person::idle()
    }

    fn on_interrupt(called: fn()) {
        let _ = STOPPED.set(called);
        for signal in [libc::SIGINT, libc::SIGTERM] {
            // SAFETY: what is called only stores that it was: it does so within a signal too.
            unsafe { libc::signal(signal, stopped as *const () as libc::sighandler_t) };
        }
    }
}
