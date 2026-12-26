//! What the programs around a session need of the system they run on, beside the parts of the
//! session itself ([`Machine`]): the one for a terminal ([`crate::terminal`]) and the app. A shell
//! says it once.

use std::sync::Arc;
use std::time::Duration;

use ra_embed::SecretStore;
use ra_words::Wording;
use serde_json::Value;

use crate::combo::Binding;
use crate::config::Keys;
use crate::controls::Controls;
use crate::person::Input;
use crate::session::{Machine, Options};

pub type Heard = Box<dyn Fn(Input) + Send>;
/// Hears why the person's input goes unseen, and `None` once it is seen again.
pub type Unseen = Box<dyn Fn(Option<Wording>) + Send>;

pub trait Here: 'static {
    type Hands: Controls + 'static;
    /// Sees the person's own mouse and keyboard until it is dropped.
    type Watch;

    /// Before anything else is asked of the system; or why nothing can be done on it.
    fn open() -> Result<(), Wording>;
    /// Of the configuration, where the user names no other.
    fn keys() -> Arc<dyn Keys>;
    /// Where the ChatGPT sign-in is kept.
    fn sign_in() -> Arc<dyn SecretStore>;
    /// This computer, for a session. With `own`, the app's hot keys are taken from the keyboard now.
    fn machine(config: &Value, own: &[Binding]) -> Machine<Self::Hands>;
    /// `shell` is the program's own name. Beside them, what of the configuration could not be read.
    fn options(config: &Value, shell: &str, own: &[Binding]) -> (Options, Option<Wording>);
    fn watch(heard: Heard, unseen: Unseen) -> Result<Self::Watch, Wording>;
    /// How long ago the mouse or the keyboard was last used.
    fn idle() -> Duration;
    /// Calls `stopped` in place of ending the program when the user presses Ctrl+C.
    fn on_interrupt(stopped: fn());
}
