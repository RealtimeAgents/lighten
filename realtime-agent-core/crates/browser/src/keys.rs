//! The keys as a page is told of them, on a keyboard with the letters of a US one. The key that goes
//! with a letter for a shortcut has two names, `ctrl` and `cmd`: whichever a model writes, a page
//! gets the one it looks for on this system.

use ra_protocol::keys;
use ra_shell::plan::{Key, KeyMap};
use serde_json::{Value, json};

const SHIFT: u16 = 0x10;
const ALT: u16 = 0x12;
const CTRL: u16 = 0x11;
const META: u16 = 0x5B;
const MAIN: u16 = if cfg!(target_os = "macos") {
    META
} else {
    CTRL
};

/// Its name here, its number for the page, its place on the keyboard and what it is called there.
const NAMED: [(&str, u16, &str, &str); 29] = [
    ("enter", 0x0D, "Enter", "Enter"),
    ("tab", 0x09, "Tab", "Tab"),
    ("esc", 0x1B, "Escape", "Escape"),
    ("space", 0x20, "Space", " "),
    ("backspace", 0x08, "Backspace", "Backspace"),
    ("delete", 0x2E, "Delete", "Delete"),
    ("forwarddelete", 0x2E, "Delete", "Delete"),
    ("up", 0x26, "ArrowUp", "ArrowUp"),
    ("down", 0x28, "ArrowDown", "ArrowDown"),
    ("left", 0x25, "ArrowLeft", "ArrowLeft"),
    ("right", 0x27, "ArrowRight", "ArrowRight"),
    ("home", 0x24, "Home", "Home"),
    ("end", 0x23, "End", "End"),
    ("pageup", 0x21, "PageUp", "PageUp"),
    ("pagedown", 0x22, "PageDown", "PageDown"),
    ("insert", 0x2D, "Insert", "Insert"),
    ("menu", 0x5D, "ContextMenu", "ContextMenu"),
    ("f1", 0x70, "F1", "F1"),
    ("f2", 0x71, "F2", "F2"),
    ("f3", 0x72, "F3", "F3"),
    ("f4", 0x73, "F4", "F4"),
    ("f5", 0x74, "F5", "F5"),
    ("f6", 0x75, "F6", "F6"),
    ("f7", 0x76, "F7", "F7"),
    ("f8", 0x77, "F8", "F8"),
    ("f9", 0x78, "F9", "F9"),
    ("f10", 0x79, "F10", "F10"),
    ("f11", 0x7A, "F11", "F11"),
    ("f12", 0x7B, "F12", "F12"),
];

const MODIFIERS: [(&str, u16, &str, &str, u8); 4] = [
    ("alt", ALT, "AltLeft", "Alt", 1),
    ("ctrl", CTRL, "ControlLeft", "Control", 2),
    ("cmd", META, "MetaLeft", "Meta", 4),
    ("shift", SHIFT, "ShiftLeft", "Shift", 8),
];

/// The keys with a sign: their number, their place, the sign and the one with shift.
const SIGNS: [(u16, &str, char, char); 21] = [
    (0xC0, "Backquote", '`', '~'),
    (0x31, "Digit1", '1', '!'),
    (0x32, "Digit2", '2', '@'),
    (0x33, "Digit3", '3', '#'),
    (0x34, "Digit4", '4', '$'),
    (0x35, "Digit5", '5', '%'),
    (0x36, "Digit6", '6', '^'),
    (0x37, "Digit7", '7', '&'),
    (0x38, "Digit8", '8', '*'),
    (0x39, "Digit9", '9', '('),
    (0x30, "Digit0", '0', ')'),
    (0xBD, "Minus", '-', '_'),
    (0xBB, "Equal", '=', '+'),
    (0xDB, "BracketLeft", '[', '{'),
    (0xDD, "BracketRight", ']', '}'),
    (0xDC, "Backslash", '\\', '|'),
    (0xBA, "Semicolon", ';', ':'),
    (0xDE, "Quote", '\'', '"'),
    (0xBC, "Comma", ',', '<'),
    (0xBE, "Period", '.', '>'),
    (0xBF, "Slash", '/', '?'),
];

/// The key that types `sign`: its number, its place, and whether with shift.
fn of_sign(sign: char) -> Option<(u16, String, bool)> {
    if sign.is_ascii_alphabetic() {
        let letter = sign.to_ascii_uppercase();
        let place = format!("Key{letter}");
        return Some((letter as u16, place, sign.is_ascii_uppercase()));
    }
    let found = SIGNS.iter().find(|(.., a, b)| [*a, *b].contains(&sign));
    found.map(|(code, place, _, shifted)| (*code, (*place).into(), *shifted == sign))
}

pub struct Keyboard;

impl KeyMap for Keyboard {
    fn keys(&self, name: &str) -> Result<Vec<Key>, String> {
        let key = |name: &str, code| Key {
            name: name.into(),
            code,
        };
        let name = if name == "cmd" { "ctrl" } else { name };
        if let Some((_, code, ..)) = MODIFIERS.iter().find(|(known, ..)| *known == name) {
            return Ok(vec![key(name, *code)]);
        }
        if let Some((_, code, ..)) = NAMED.iter().find(|(known, ..)| *known == name) {
            return Ok(vec![key(name, *code)]);
        }
        let mut letters = name.chars();
        let (Some(sign), None) = (letters.next(), letters.next()) else {
            return Err(format!("there is no {name} key here"));
        };
        let found = of_sign(sign);
        let found = found.ok_or_else(|| format!("no key here types {name}; type it as text"))?;
        let (code, _, shifted) = found;
        let shift = shifted.then(|| key("shift", SHIFT));
        Ok(shift.into_iter().chain([key(name, code)]).collect())
    }

    fn system(&self, name: &str) -> Option<Result<Key, String>> {
        keys::is_system(name).then(|| Err(format!("there is no {name} key here")))
    }
}

/// The modifiers' bits as the browser counts them.
pub fn bits(held: &[Key]) -> u8 {
    let bit = |key: &Key| MODIFIERS.iter().find(|(name, ..)| *name == key.name);
    let bits = held.iter().filter_map(bit).map(|(_, code, .., bit)| {
        // `ctrl` stands for whichever goes with a letter on this system.
        if *code == CTRL && MAIN == META {
            4
        } else {
            *bit
        }
    });
    bits.sum()
}

/// What the browser itself does for a shortcut where a page's own keys do not: on a Mac those of
/// its menu.
fn command(name: &str, shift: bool) -> Option<&'static str> {
    Some(match (name, shift) {
        ("a", _) => "selectAll",
        ("c", _) => "copy",
        ("x", _) => "cut",
        ("v", _) => "paste",
        ("z", false) => "undo",
        ("z", true) => "redo",
        _ => return None,
    })
}

/// Whether the event of a key that goes down puts something into the field it goes to: a sign, or what
/// was copied.
pub fn writes(event: &Value) -> bool {
    let pastes = event["commands"][0] == "paste"
        || event["key"] == "Insert"
            && event["modifiers"]
                .as_u64()
                .is_some_and(|bits| bits & 8 != 0);
    let text = event["text"].as_str();
    pastes || text.is_some_and(|text| text != "\r")
}

/// The event that a key goes down, or up; `held` are those down with it.
pub fn event(key: &Key, held: &[Key], down: bool) -> Value {
    let bits = bits(held);
    let (place, called) = match (
        MODIFIERS.iter().find(|(name, ..)| *name == key.name),
        NAMED.iter().find(|(name, ..)| *name == key.name),
    ) {
        (Some((.., place, called, _)), _) => match key.code == CTRL && MAIN == META {
            true => ("MetaLeft".to_string(), "Meta".to_string()),
            false => (place.to_string(), called.to_string()),
        },
        (_, Some((.., place, called))) => (place.to_string(), called.to_string()),
        _ => {
            let sign = key.name.chars().next().unwrap_or(' ');
            let place = of_sign(sign).map_or(String::new(), |(_, place, _)| place);
            let shifted = bits & 8 != 0 && sign.is_ascii_lowercase();
            let sign = if shifted {
                sign.to_ascii_uppercase()
            } else {
                sign
            };
            (place, sign.to_string())
        }
    };
    let code = if key.code == CTRL { MAIN } else { key.code };
    let mut event = json!({
        "type": if down { "rawKeyDown" } else { "keyUp" }, "modifiers": bits, "key": called,
        "code": place, "windowsVirtualKeyCode": code,
    });
    if !down {
        return event;
    }
    let text = match key.name.as_str() {
        "enter" => Some("\r".to_string()),
        _ => (called.chars().count() == 1).then(|| called.clone()),
    };
    // With one of the others held it is a shortcut and types nothing.
    if bits & !8 == 0
        && let Some(text) = text
    {
        event["type"] = "keyDown".into();
        event["text"] = text.into();
    }
    if bits & 6 != 0
        && let Some(command) = command(&key.name, bits & 8 != 0)
    {
        event["commands"] = json!([command]);
    }
    event
}

/// The events that type one sign as a key does; `None` for one that no key here types. A space is only
/// its sign, without the key: that would press a button, where a field has passed the keyboard on.
pub fn typed(sign: char) -> Option<Vec<Value>> {
    if sign == ' ' {
        return Some(vec![json!({"type": "char", "key": " ", "text": " "})]);
    }
    let (code, place, _) = of_sign(sign)?;
    let event = |kind: &str| {
        json!({
            "type": kind, "key": sign.to_string(), "code": place, "windowsVirtualKeyCode": code,
        })
    };
    let mut down = event("keyDown");
    down["text"] = sign.to_string().into();
    Some(vec![down, event("keyUp")])
}
