//! The keys an action may name: the one table of them.
//!
//! A key has one name, in lower case and one word. What models write for it otherwise is read
//! here and nowhere else: whatever takes keys that somebody wrote (a command line, a policy)
//! passes them through [`pressed`] or [`held`], and from there on the gate, the records and the
//! shell see the one name. What a key does on a machine is the shell's: `delete` is the key so
//! labelled, which deletes backwards on a Mac and forwards elsewhere.
//!
//! To add a key, add its line to [`KEYS`], and then to the grammar, the Mac
//! shell (`realtime-agent-mac/Sources/Input/Keys.swift`) and the list for people (`docs/use/mcp.md`).

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::{Action, Platform};

/// One key.
#[derive(Debug, PartialEq, Eq)]
pub struct Key {
    pub name: &'static str,
    pub kind: Kind,
    /// Its other spellings, in lower case and without `_` and `-`, which are read in any case and
    /// with them: `Page_Down` is `pagedown`.
    pub also: &'static [&'static str],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Modifier,
    /// Any other key with a name.
    Named,
    /// Volume, brightness and playback. The computer itself takes such a key, whatever window is
    /// in front: it needs no keyboard focus, goes with no other key and is not held.
    System,
    /// A character, whose name is itself. Letters and digits need no line of their own.
    Character,
}

/// Every key, but for the letters and the digits.
///
/// The other spellings are those of
/// - the web, the names Playwright takes: `key` values (<https://www.w3.org/TR/uievents-key/>), and
///   of the `code` values those in Playwright's list
///   (<https://playwright.dev/docs/api/class-keyboard>, `usKeyboardLayout.ts`);
/// - xdotool, which Anthropic's computer use writes for: X keysyms (`X11/keysymdef.h`,
///   `X11/XF86keysym.h`; <https://github.com/anthropics/claude-quickstarts>, `tools/computer.py`);
/// - OpenAI's computer use, in capitals (`examples/tools/computer_use.py` of
///   <https://github.com/openai/openai-agents-python>, `examples/sdk_booking.py` of
///   <https://github.com/openai/openai-cua-sample-app>);
/// - short ones, such as `ctl` and `bksp`.
pub const KEYS: &[Key] = {
    use Kind::{Character, Modifier, Named, System};
    const fn key(name: &'static str, kind: Kind, also: &'static [&'static str]) -> Key {
        Key { name, kind, also }
    }
    &[
        key(
            "cmd",
            Modifier,
            &[
                "command", "meta", "super", "win", "windows", "metaleft", "metal", "superl",
            ],
        ),
        key(
            "ctrl",
            Modifier,
            &["control", "ctl", "controlleft", "controll"],
        ),
        key("alt", Modifier, &["option", "opt", "altleft", "altl"]),
        key("shift", Modifier, &["shiftleft", "shiftl"]),
        key("fn", Modifier, &[]),
        key("enter", Named, &["return", "ret"]),
        key("tab", Named, &[]),
        key("esc", Named, &["escape"]),
        key("space", Named, &["spacebar"]),
        key("delete", Named, &["del"]),
        key("backspace", Named, &["bksp"]),
        key("forwarddelete", Named, &["fwddelete", "deleteforward"]),
        key("up", Named, &["arrowup", "uparrow"]),
        key("down", Named, &["arrowdown", "downarrow"]),
        key("left", Named, &["arrowleft", "leftarrow"]),
        key("right", Named, &["arrowright", "rightarrow"]),
        key("home", Named, &[]),
        key("end", Named, &[]),
        key("pageup", Named, &["pgup"]),
        key("pagedown", Named, &["pgdn", "pgdown"]),
        key("f1", Named, &[]),
        key("f2", Named, &[]),
        key("f3", Named, &[]),
        key("f4", Named, &[]),
        key("f5", Named, &[]),
        key("f6", Named, &[]),
        key("f7", Named, &[]),
        key("f8", Named, &[]),
        key("f9", Named, &[]),
        key("f10", Named, &[]),
        key("f11", Named, &[]),
        key("f12", Named, &[]),
        key(
            "volumeup",
            System,
            &["audiovolumeup", "xf86audioraisevolume"],
        ),
        key(
            "volumedown",
            System,
            &["audiovolumedown", "xf86audiolowervolume"],
        ),
        key(
            "mute",
            System,
            &["audiovolumemute", "xf86audiomute", "volumemute"],
        ),
        // One key does both: which of the two it does, what plays decides.
        key(
            "playpause",
            System,
            &[
                "mediaplaypause",
                "mediaplay",
                "mediapause",
                "xf86audioplay",
                "xf86audiopause",
            ],
        ),
        key("nexttrack", System, &["mediatracknext", "xf86audionext"]),
        key(
            "previoustrack",
            System,
            &["mediatrackprevious", "xf86audioprev", "prevtrack"],
        ),
        key("brightnessup", System, &["xf86monbrightnessup"]),
        key("brightnessdown", System, &["xf86monbrightnessdown"]),
        key("+", Character, &["plus"]),
        key("-", Character, &["minus"]),
        key("=", Character, &["equal", "equals"]),
        key(",", Character, &["comma"]),
        key(".", Character, &["period"]),
        key("/", Character, &["slash"]),
        key("\\", Character, &["backslash"]),
        key(";", Character, &["semicolon"]),
        key("'", Character, &["quote", "apostrophe"]),
        key("`", Character, &["backquote", "grave", "backtick"]),
        key("[", Character, &["bracketleft"]),
        key("]", Character, &["bracketright"]),
        key("_", Character, &["underscore"]),
        key(":", Character, &["colon"]),
        key("\"", Character, &["quotedbl"]),
        key("<", Character, &["less"]),
        key(">", Character, &["greater"]),
        key("?", Character, &["question"]),
        key("!", Character, &["exclam"]),
        key("@", Character, &["at"]),
        key("#", Character, &["numbersign"]),
        key("$", Character, &["dollar"]),
        key("%", Character, &["percent"]),
        key("^", Character, &["asciicircum"]),
        key("&", Character, &["ampersand"]),
        key("*", Character, &["asterisk"]),
        key("(", Character, &["parenleft"]),
        key(")", Character, &["parenright"]),
        key("{", Character, &["braceleft"]),
        key("}", Character, &["braceright"]),
        key("|", Character, &["bar"]),
        key("~", Character, &["asciitilde"]),
    ]
};

/// Every spelling of every key.
static SPELLINGS: LazyLock<HashMap<&'static str, &'static Key>> = LazyLock::new(|| {
    KEYS.iter()
        .flat_map(|key| {
            let spellings = std::iter::once(&key.name).chain(key.also);
            spellings.map(move |spelling| (*spelling, key))
        })
        .collect()
});

/// The names of the keys with one, as the grammar and a refusal list them.
pub fn names() -> impl Iterator<Item = &'static str> {
    let named = KEYS.iter().filter(|key| key.kind != Kind::Character);
    named.map(|key| key.name)
}

/// Whether `name`, a key's own name, is a key the computer itself takes ([`Kind::System`]).
pub fn is_system(name: &str) -> bool {
    SPELLINGS
        .get(name)
        .is_some_and(|key| key.kind == Kind::System)
}

/// Whether the keys are the system's own for going to another app: the switch from one to the next, the
/// search that opens one, and on a PC all that the Windows key does. Any other shortcut is one of the
/// app in front, and a window of another app that comes after it came by itself.
pub fn switches_app(keys: &[String], platform: Platform) -> bool {
    let has = |name: &str| keys.iter().any(|key| key == name);
    match platform {
        Platform::Macos => has("cmd") && (has("tab") || has("space")),
        _ => has("cmd") || has("alt") && (has("tab") || has("esc")),
    }
}

/// Whether the action presses such a key: no window takes it, whatever is in front, and the
/// screen need not show what it did.
pub fn to_computer(action: &Action) -> bool {
    matches!(action, Action::Key { keys, .. } if keys.iter().any(|key| is_system(key)))
}

/// The name of the key somebody wrote as `written`, or why it is none.
pub fn standard(written: &str) -> Result<String, String> {
    // The web's own name for the space bar.
    if written == " " {
        return Ok("space".to_owned());
    }
    let lower = written.trim().to_lowercase();
    if lower.chars().count() == 1 {
        return Ok(lower);
    }
    let bare = match lower.contains(['_', '-']) {
        true => lower.replace(['_', '-'], ""),
        false => lower,
    };
    if let Some(key) = SPELLINGS.get(bare.as_str()) {
        return Ok(key.name.to_owned());
    }
    // `KeyA` and `Digit1`, the web's `code` values.
    let place = [
        bare.strip_prefix("key")
            .filter(|key| key.len() == 1 && key.as_bytes()[0].is_ascii_lowercase()),
        bare.strip_prefix("digit")
            .filter(|digit| digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit()),
    ];
    match place.into_iter().flatten().next() {
        Some(character) => Ok(character.to_owned()),
        None => Err(format!(
            "`{written}` is not a key: use one character or one of {}",
            names().collect::<Vec<_>>().join(" ")
        )),
    }
}

/// The keys of `cmd+shift+z` as they are written. A `+` at the end after another, as in `cmd++`,
/// is the plus key, and so is one alone.
pub fn split(word: &str) -> Vec<&str> {
    if word == "+" {
        return vec!["+"];
    }
    match word.strip_suffix("++") {
        Some(others) => others.split('+').chain(["+"]).collect(),
        None => word.split('+').collect(),
    }
}

/// The names of the keys somebody wrote to press together, or why they cannot be.
pub fn pressed<'a>(written: impl IntoIterator<Item = &'a str>) -> Result<Vec<String>, String> {
    let keys: Vec<String> = written
        .into_iter()
        .map(standard)
        .collect::<Result<_, _>>()?;
    match keys.len() {
        1 => Ok(keys),
        _ => without_system(keys),
    }
}

/// The same for keys that stay down: until they are let go, for a while, or during a click.
pub fn held<'a>(written: impl IntoIterator<Item = &'a str>) -> Result<Vec<String>, String> {
    without_system(
        written
            .into_iter()
            .map(standard)
            .collect::<Result<_, _>>()?,
    )
}

fn without_system(keys: Vec<String>) -> Result<Vec<String>, String> {
    match keys.iter().find(|key| is_system(key)) {
        Some(key) => Err(format!(
            "`{key}` goes to the computer itself, not to an app: it is pressed alone and not \
             held, as in press {key} x3"
        )),
        None => Ok(keys),
    }
}
