//! When the session starts again by itself for a change of the settings: once the user has stopped
//! changing things and nothing would be lost. The Mac's `SettingsChange.swift`.

use std::time::{Duration, Instant};

/// Changes made together have one start.
const SETTLE: Duration = Duration::from_secs(1);

#[derive(Debug, Default)]
pub struct Renewal {
    changed: Option<Instant>,
}

impl Renewal {
    pub fn changed(&mut self, at: Instant) {
        self.changed = Some(at);
    }

    /// A session starts, with every change so far.
    pub fn applied(&mut self) {
        self.changed = None;
    }

    /// Whether a change waits for the task to end.
    pub fn waits(&self, busy: bool) -> bool {
        busy && self.changed.is_some()
    }

    pub fn is_due(&self, now: Instant, busy: bool) -> bool {
        let settled = |at: Instant| now.duration_since(at) >= SETTLE;
        !busy && self.changed.is_some_and(settled)
    }
}
