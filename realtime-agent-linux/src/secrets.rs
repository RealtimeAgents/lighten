//! The models' keys and the ChatGPT sign-in, in the desktop's Secret Service: GNOME's keyring or
//! KDE's wallet, whose own programs show them and can remove them.

use keyring::{Entry, Error};
use ra_shell::config::Keys;
use ra_words::say;

#[derive(Debug, Clone)]
pub struct Secrets {
    /// What all of the entries are kept under.
    pub service: &'static str,
}

pub const KEYS: Secrets = Secrets { service: "Lighten" };

/// The entry that holds the ChatGPT sign-in.
pub const CHATGPT: &str = "ChatGPT sign-in";

impl Secrets {
    fn entry(&self, name: &str) -> Result<Entry, String> {
        Entry::new(self.service, name).map_err(said)
    }
}

/// Does it on a thread of its own. The keyring waits for the desktop's answer with a runtime of its own,
/// and that panics on a thread that drives one already, as where a request asks for the sign-in.
fn apart<T: Send>(work: impl FnOnce() -> Result<T, Error> + Send) -> Result<T, Error> {
    std::thread::scope(|scope| scope.spawn(work).join())
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// The error in words, without what is kept.
fn said(error: Error) -> String {
    let why = match error {
        Error::PlatformFailure(why) | Error::NoStorageAccess(why) => why.to_string(),
        Error::BadEncoding(_) => "an entry is not text".into(),
        other => other.to_string(),
    };
    say!("system.keyring", why = why).shown()
}

impl Keys for Secrets {
    fn place(&self) -> String {
        say!("place.keyring").shown()
    }

    fn find(&self, name: &str) -> Result<Option<String>, String> {
        let entry = self.entry(name)?;
        match apart(|| entry.get_password()) {
            Ok(value) => Ok(Some(value)),
            Err(Error::NoEntry) => Ok(None),
            Err(error) => Err(said(error)),
        }
    }

    fn save(&self, name: &str, value: &str) -> Result<(), String> {
        let entry = self.entry(name)?;
        apart(|| entry.set_password(value)).map_err(said)
    }

    fn delete(&self, name: &str) -> Result<(), String> {
        let entry = self.entry(name)?;
        match apart(|| entry.delete_credential()) {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(error) => Err(said(error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the ChatGPT sign-in is, while a request is made. Whether this computer has a keyring does not
    /// matter: without one it is an error in words.
    #[test]
    fn the_keyring_can_be_asked_from_a_task_of_the_runtime() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let found = runtime.block_on(async { KEYS.find("a name that nothing has") });
        assert!(!matches!(found, Ok(Some(_))));
    }
}
