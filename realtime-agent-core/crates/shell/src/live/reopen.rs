//! When devices that changed or stopped by themselves are opened again, and when it is given up:
//! headphones are plugged in, a microphone is pulled out, the computer wakes up.
//!
//! The times are of a clock that stands still while the computer sleeps: a device that went as it
//! fell asleep is given its while once it is awake.

use ra_protocol::Micros;
use ra_words::{Wording, say};

use super::Sound;

/// After a change, or once the computer wakes up, a device may need a while to be there.
const WITHIN: Micros = 8_000_000;
/// Devices that have worked for this long are there: what comes later is another change.
const WORKS: Micros = 3_000_000;

#[derive(Debug, Default)]
pub struct Reopen {
    opened: Option<Micros>,
    /// Since when they are not there, or not for long.
    trouble: Option<Micros>,
}

impl Reopen {
    /// They are open and at work.
    pub fn opened(&mut self, now: Micros) -> Vec<Sound> {
        self.opened = Some(now);
        let again = self
            .trouble
            .map(|_| Sound::Changed(say!("sound.changed_live")));
        std::iter::once(Sound::Opened).chain(again).collect()
    }

    /// They are open no more, or did not open: `why`, in words for the user, or none when others
    /// are to be used. After [`Sound::Failed`] it is over; else they are to be opened again.
    pub fn ended(&mut self, why: Option<Wording>, now: Micros) -> Option<Sound> {
        let opened = self.opened.take();
        if opened.is_some_and(|since| now - since >= WORKS) {
            self.trouble = None;
        }
        match (self.trouble, opened, why) {
            // They never were there.
            (None, None, Some(why)) => return Some(Sound::Failed(why)),
            (Some(since), _, why) if now - since >= WITHIN => {
                let why = why.unwrap_or_else(|| say!("sound.keeps_changing"));
                return Some(Sound::Failed(say!("sound.changed_and_failed", why = why)));
            }
            _ => {}
        }
        self.trouble.get_or_insert(now);
        opened.map(|_| Sound::Reopening)
    }
}
