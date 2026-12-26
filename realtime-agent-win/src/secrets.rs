//! The models' keys and the ChatGPT sign-in, in the Windows Credential Manager of this user,
//! where Windows itself shows them and can remove them.

use keyring::{Entry, Error};
use ra_shell::config::Keys;
use ra_words::say;

/// The most bytes the Credential Manager takes for one entry (`CRED_MAX_CREDENTIAL_BLOB_SIZE`).
/// A sign-in is longer: a full entry goes on in the next.
const FULL: usize = 5 * 512;

#[derive(Debug, Clone)]
pub struct Credentials {
    /// What all of the entries are kept under.
    pub service: &'static str,
}

pub const KEYS: Credentials = Credentials { service: "Lighten" };

/// The entry that holds the ChatGPT sign-in.
pub const CHATGPT: &str = "ChatGPT sign-in";

impl Credentials {
    fn entry(&self, name: &str, part: usize) -> Result<Entry, String> {
        let name = match part {
            0 => name.to_string(),
            part => format!("{name} ({})", part + 1),
        };
        Entry::new(self.service, &name).map_err(said)
    }

    fn part(&self, name: &str, part: usize) -> Result<Option<Vec<u8>>, String> {
        match self.entry(name, part)?.get_secret() {
            Ok(value) => Ok(Some(value)),
            Err(Error::NoEntry) => Ok(None),
            Err(error) => Err(said(error)),
        }
    }

    /// Removes the entries of `name` from the numbered one on.
    fn cut(&self, name: &str, from: usize) -> Result<(), String> {
        for part in from.. {
            match self.entry(name, part)?.delete_credential() {
                Ok(()) => {}
                Err(Error::NoEntry) => break,
                Err(error) => return Err(said(error)),
            }
        }
        Ok(())
    }
}

/// The error in words, without what is kept.
fn said(error: Error) -> String {
    let why = match error {
        Error::PlatformFailure(why) | Error::NoStorageAccess(why) => why.to_string(),
        Error::BadEncoding(_) => "an entry is not text".into(),
        other => other.to_string(),
    };
    say!("place.refused", why = why).shown()
}

impl Keys for Credentials {
    fn place(&self) -> String {
        say!("place.windows").shown()
    }

    fn find(&self, name: &str) -> Result<Option<String>, String> {
        let Some(mut all) = self.part(name, 0)? else {
            return Ok(None);
        };
        let mut part = 0;
        let mut last = all.len();
        while last == FULL {
            part += 1;
            let more = self.part(name, part)?.unwrap_or_default();
            last = more.len();
            all.extend(more);
        }
        let text = String::from_utf8(all);
        text.map(Some)
            .map_err(|_| said(Error::BadEncoding(Vec::new())))
    }

    fn save(&self, name: &str, value: &str) -> Result<(), String> {
        let bytes = value.as_bytes();
        let parts = bytes.len() / FULL + 1;
        for part in 0..parts {
            // The last one is not full, and may be empty.
            let piece = &bytes[part * FULL..bytes.len().min((part + 1) * FULL)];
            self.entry(name, part)?.set_secret(piece).map_err(said)?;
        }
        self.cut(name, parts)
    }

    fn delete(&self, name: &str) -> Result<(), String> {
        self.cut(name, 0)
    }
}
