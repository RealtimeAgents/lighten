//! One session at a time works with the user's mouse and keyboard. Two would hear one press of the
//! answer keys and take it for a yes to both their questions, and each would take what the other posts
//! for nobody's: it carries the mark of this app.

use std::fs::{File, TryLockError};
use std::path::PathBuf;

use ra_words::{Wording, say};

/// The right to watch the user's input. The system takes it back when the program ends, however it does.
#[derive(Debug)]
pub struct Alone(#[allow(dead_code)] File);

impl Alone {
    /// `desktop` is the system's name for the one it works on: a computer may have several.
    pub fn claim(desktop: &str) -> Result<Self, Wording> {
        let not = |error: std::io::Error| say!("input.not_watched", why = error.to_string());
        let file = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(place(desktop))
            .map_err(not)?;
        match file.try_lock() {
            Ok(()) => Ok(Self(file)),
            Err(TryLockError::WouldBlock) => Err(say!("input.another_session")),
            Err(TryLockError::Error(error)) => Err(not(error)),
        }
    }
}

/// In a folder of this user's: another user of the computer has a desktop of their own.
pub fn place(desktop: &str) -> PathBuf {
    let desktop = desktop.replace(|letter: char| !letter.is_ascii_alphanumeric(), "-");
    let own = dirs::runtime_dir().or_else(dirs::data_local_dir);
    own.unwrap_or_else(std::env::temp_dir)
        .join(format!("realtime-agent-{desktop}.lock"))
}
