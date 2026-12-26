//! Which of the user's two switches, Live and Persistent, a team was made for.

use ra_words::{Wording, say};
use serde::{Deserialize, Serialize};

/// The switches a team takes. What is not said is not taken, and cannot be turned on
/// while it is in use.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Takes {
    /// Its tasks go well while the user talks with a Live model in front of it.
    pub live: bool,
    /// It works on by itself until the goal is reached, changes its way when one fails, goes on
    /// without an answer, and can be paused at any moment.
    pub persistent: bool,
    /// Both at once.
    pub both: bool,
}

/// Why a switch cannot be turned on, for the user; none for one that can.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct WhyNot {
    pub live: Option<Wording>,
    pub persistent: Option<Wording>,
}

impl Takes {
    pub const ALL: Self = Self {
        live: true,
        persistent: true,
        both: true,
    };

    pub(crate) fn all() -> Self {
        Self::ALL
    }

    /// What both take.
    pub(super) fn and(self, other: Self) -> Self {
        Self {
            live: self.live && other.live,
            persistent: self.persistent && other.persistent,
            both: self.both && other.both,
        }
    }

    /// What keeps each switch from being turned on as the two stand now. `title` is what Settings
    /// calls the team.
    pub fn why_not(&self, title: &str, live_on: bool, persistent_on: bool) -> WhyNot {
        let (live, persistent) = (say!("switch.live"), say!("switch.persistent"));
        let why = |taken: bool, on: bool, name: &Wording, other_on: bool, other: &Wording| {
            if !taken {
                Some(say!("not_made_for.one", title = title, what = name))
            } else if !on && other_on && !self.both {
                Some(say!("not_made_for.both", title = title, other = other))
            } else {
                None
            }
        };
        WhyNot {
            live: why(self.live, live_on, &live, persistent_on, &persistent),
            persistent: why(self.persistent, persistent_on, &persistent, live_on, &live),
        }
    }
}

impl WhyNot {
    /// With what `other` says where this says nothing.
    pub(super) fn or(self, other: Self) -> Self {
        Self {
            live: self.live.or(other.live),
            persistent: self.persistent.or(other.persistent),
        }
    }
}
