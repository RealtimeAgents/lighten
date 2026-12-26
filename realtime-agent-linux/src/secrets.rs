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
        match self.entry(name)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(Error::NoEntry) => Ok(None),
            Err(error) => Err(said(error)),
        }
    }

    fn save(&self, name: &str, value: &str) -> Result<(), String> {
        self.entry(name)?.set_password(value).map_err(said)
    }

    fn delete(&self, name: &str) -> Result<(), String> {
        match self.entry(name)?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(error) => Err(said(error)),
        }
    }
}
