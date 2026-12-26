//! The talk of a session that ended with Live on, for the one that comes after it to go on with: the
//! shell starts a new session for a change of the settings, and the user is not to begin anew for
//! that.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::time::Instant;

use super::Line;

/// The next session starts at once. What is older than this the user has put behind them.
const FOR: Duration = Duration::from_secs(60);

/// Where a session leaves its talk. Every session of one app has the same one
/// ([`crate::Config::talk`]).
#[derive(Debug, Clone, Default)]
pub struct Talk(Arc<Mutex<Option<Left>>>);

/// It says nothing about how a session works.
impl PartialEq for Talk {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[derive(Debug)]
pub(super) struct Left {
    /// The configuration's name for the model it was with, which alone can go on from the handle.
    pub(super) model: String,
    pub(super) handle: Option<String>,
    pub(super) lines: Vec<Line>,
    pub(super) at: Instant,
}

impl Talk {
    pub(super) fn leave(&self, left: Left) {
        *self.0.lock().unwrap() = Some(left);
    }

    /// What there is to go on with, which is gone from here then.
    pub(super) fn take(&self) -> Option<Left> {
        let left = self.0.lock().unwrap().take();
        left.filter(|left| left.at.elapsed() <= FOR)
    }
}
