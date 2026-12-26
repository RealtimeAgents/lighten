//! Where an action would land: the windows under a press, and the one that has the keyboard. The
//! gate judges by the newest frame; a shell looks again, just before it posts.

use ra_embed::OutcomeName;
use ra_protocol::{AllowedApps, Point};

use serde::Deserialize;

use crate::plan::Act;
use crate::risk::Under;

/// A window at a point, the topmost first.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowAt {
    pub pid: i64,
    pub app_id: Option<String>,
    /// It lets clicks through where nothing is drawn, as far as can be known: a window that
    /// covers a display above the others may be such a one.
    pub may_let_through: bool,
    /// It covers its whole display.
    pub covers_display: bool,
    /// It is the system's own: a menu, the taskbar.
    #[serde(default)]
    pub system: bool,
}

impl WindowAt {
    /// Whether a click there is sure to land in it. One that is `meant` for its app does also in the
    /// app's own menus and lists that drop down, where they reach out over the edge of their window.
    pub fn takes_clicks(&self, meant: Option<i64>) -> bool {
        !self.may_let_through || meant == Some(self.pid) && !self.covers_display
    }
}

/// Why nothing of an action was posted.
#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    pub outcome: OutcomeName,
    pub detail: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Landing {
    pub excluded: Vec<String>,
    pub allowed: AllowedApps,
}

impl Default for Landing {
    fn default() -> Self {
        Self {
            excluded: Vec::new(),
            allowed: AllowedApps::All {},
        }
    }
}

impl Landing {
    /// Why nothing of these is posted, by what is under their presses. `pid` is the app the model
    /// aimed at.
    pub fn refusal(&self, acts: &[Act], pid: Option<i64>, under: &dyn Under) -> Option<Refusal> {
        if pid.is_none() && self.excluded.is_empty() && self.allowed == (AllowedApps::All {}) {
            return None;
        }
        let mut pressed = false;
        let mut read: Vec<Point> = Vec::new();
        for act in acts {
            let Act::Button { at, down, .. } = act else {
                continue;
            };
            pressed |= down;
            // One that only goes up is let go wherever it is.
            if !pressed || read.contains(at) {
                continue;
            }
            // A drag's target is where it begins.
            let meant = pid.filter(|_| read.is_empty());
            read.push(*at);
            if let Some(why) = self.refusal_at(&under.windows(*at), meant) {
                return Some(why);
            }
        }
        None
    }

    fn refusal_at(&self, windows: &[WindowAt], pid: Option<i64>) -> Option<Refusal> {
        let not_allowed = |detail| {
            Some(Refusal {
                outcome: OutcomeName::NotAllowed,
                detail,
            })
        };
        for window in windows {
            if self.is_excluded(window.app_id.as_deref()) {
                return not_allowed(
                    "a window of an app the user keeps out of the picture is there",
                );
            }
            let sure = window.takes_clicks(pid);
            if let AllowedApps::Only { apps } = &self.allowed
                && (sure || !window.covers_display)
                && !window.app_id.as_ref().is_some_and(|app| apps.contains(app))
            {
                return not_allowed("a window of another app is there");
            }
            if !sure {
                continue;
            }
            return match pid {
                Some(pid) if pid != window.pid && !window.system => Some(Refusal {
                    outcome: OutcomeName::Stale,
                    detail: "a window of another app is over it",
                }),
                _ => None,
            };
        }
        None
    }

    pub fn is_excluded(&self, app: Option<&str>) -> bool {
        app.is_some_and(|app| self.excluded.iter().any(|excluded| excluded == app))
    }
}

/// Why keys meant for this window of this app are not pressed, by which has the keyboard. The app is
/// asked only when another of its windows is in front: a list of suggestions under a field is one too,
/// and leaves the keyboard where it was.
pub fn keys_refusal(pid: i64, window: u32, under: &dyn Under) -> Option<Refusal> {
    let (front, shown) = under.front()?;
    let stale = |detail| {
        Some(Refusal {
            outcome: OutcomeName::Stale,
            detail,
        })
    };
    if front != pid {
        return stale("another app has the keyboard now");
    }
    if shown? == window || under.has_keyboard(pid)? == window {
        return None;
    }
    stale("another window has the keyboard now")
}
