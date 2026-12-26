//! The systems the app runs on, and what a key does on each that is pressed with others held, and how
//! a question writes it. This is all in which they differ for the judgement before an action
//! ([`crate::risk`]).

use serde::Deserialize;

use crate::plan::Mods;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum System {
    Mac,
    Windows,
    Linux,
}

/// What a key would do that the user may have to say yes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyDoes {
    Enter,
    Space,
    SendsMail,
    /// `surely`: in every app.
    Quits {
        surely: bool,
    },
    ClosesApp,
    /// `whole`: the window with every tab, and not one tab of it.
    Closes {
        whole: bool,
    },
    Pastes,
    Trashes,
    Deletes,
    EmptiesTrash,
}

impl System {
    /// The one this was built for. The Mac's shell says itself that it is one: what else runs there, as
    /// the browser of its own does, is given the keys of a PC.
    pub const HERE: Self = match cfg!(windows) {
        true => Self::Windows,
        false => Self::Linux,
    };

    pub(crate) fn does(self, key: &str, held: Mods) -> Option<KeyDoes> {
        use KeyDoes::*;
        let deleted = |empties: bool| match (held.shift, held.alt) {
            (true, _) if empties => EmptiesTrash,
            (true, _) => Deletes,
            (_, true) if empties => Deletes,
            _ => Trashes,
        };
        Some(match (self, key) {
            (_, "enter") => Enter,
            (_, "space") => Space,
            (Self::Mac, "d") if held.win && held.shift => SendsMail,
            (Self::Mac, _) if !held.win => return None,
            (Self::Mac, "q") => Quits { surely: true },
            // Alone it closes one tab where there are several.
            (Self::Mac, "w") => Closes {
                whole: held.shift || held.alt,
            },
            (Self::Mac, "v") => Pastes,
            (Self::Mac, "delete" | "backspace" | "forwarddelete") => deleted(true),
            (Self::Mac, _) => return None,
            (_, "s") if held.alt => SendsMail,
            (_, "q") if held.ctrl => Quits { surely: false },
            (_, "f4") if held.alt => ClosesApp,
            // One tab, or one of an app's documents.
            (_, "f4" | "w") if held.ctrl => Closes { whole: held.shift },
            (_, "v") if held.ctrl => Pastes,
            (_, "insert") if held.shift => Pastes,
            (_, "delete" | "forwarddelete") => deleted(false),
            (_, "d") if held.ctrl => deleted(false),
            _ => return None,
        })
    }

    /// The key of what is said for `key` on this system ([`ra_words::on`]).
    pub(crate) fn says(self, key: &str) -> String {
        let name = match self {
            Self::Mac => "macos",
            // The browser of the app's own there, which only takes a PC's keys ([`Self::HERE`]).
            Self::Linux if cfg!(target_os = "macos") => "macos",
            Self::Windows => "windows",
            Self::Linux => "linux",
        };
        ra_words::on(name, key)
    }

    /// Whether Enter is pressed as a shortcut, which sends what is written wherever the keyboard is in it.
    pub(crate) fn is_shortcut(self, held: Mods) -> bool {
        match self {
            Self::Mac => held.win,
            Self::Windows | Self::Linux => held.ctrl,
        }
    }

    /// Whether Enter goes to a terminal's window, which it makes full screen, and not to its line.
    pub(crate) fn is_for_the_window(self, held: Mods) -> bool {
        match self {
            Self::Mac => held.win,
            Self::Windows | Self::Linux => held.alt,
        }
    }

    /// The keys as this system writes them: "Command-Shift-W", "Ctrl+Shift+W".
    pub fn chord(self, held: Mods, key: &str) -> String {
        let win = self.label("cmd");
        let (between, names) = match self {
            Self::Mac => (
                "-",
                [
                    (held.win, "Command"),
                    (held.shift, "Shift"),
                    (held.alt, "Option"),
                    (held.ctrl, "Control"),
                ],
            ),
            Self::Windows | Self::Linux => (
                "+",
                [
                    (held.win, &*win),
                    (held.ctrl, "Ctrl"),
                    (held.alt, "Alt"),
                    (held.shift, "Shift"),
                ],
            ),
        };
        let down = names.into_iter().filter(|(down, _)| *down);
        let mut parts: Vec<String> = down.map(|(_, name)| name.into()).collect();
        parts.push(self.label(key));
        parts.join(between)
    }

    /// A key as its keyboard has it written.
    pub fn label(self, key: &str) -> String {
        match (self, key) {
            (Self::Mac, "enter") => "Return".into(),
            (Self::Mac, "backspace") => "Delete".into(),
            (Self::Mac, "forwarddelete") => "Forward Delete".into(),
            (Self::Windows, "cmd") => "Win".into(),
            (Self::Linux, "cmd") => "Super".into(),
            (Self::Windows | Self::Linux, "forwarddelete") => "Delete".into(),
            _ => {
                let mut letters = key.chars();
                letters.next().map_or(String::new(), |first| {
                    first.to_uppercase().collect::<String>() + letters.as_str()
                })
            }
        }
    }
}
