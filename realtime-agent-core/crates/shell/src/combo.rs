//! Hot keys, as the configuration file's `hotkeys` writes them: modifiers, then one key, joined
//! by `+`, all lower case (`control+shift+space`; docs/code/bridge.md lists the names).

use ra_protocol::{HotkeyName, keys};
use ra_words::{Wording, say};
use serde_json::Value;

use crate::keyboard::System;
use crate::plan::Mods;
use crate::plan::{Held, Key};

/// Modifiers and the key pressed with them, by its one name.
#[derive(Debug, Clone, PartialEq)]
pub struct Combo {
    pub mods: Mods,
    pub key: String,
}

impl Combo {
    pub fn read(text: &str) -> Result<Self, Wording> {
        let mut mods = Mods::default();
        let mut key = None;
        for part in text.split('+') {
            match (part, keys::standard(part)) {
                ("control", _) => mods.ctrl = true,
                ("option", _) => mods.alt = true,
                ("shift", _) => mods.shift = true,
                ("command", _) => mods.win = true,
                (_, Ok(name)) if key.is_none() && !keys::is_system(&name) => key = Some(name),
                _ => {
                    return Err(say!("hotkey.no_key", keys = text, part = part));
                }
            }
        }
        match key {
            Some(key) if mods != Mods::default() => Ok(Self { mods, key }),
            _ => Err(say!("hotkey.no_modifier", keys = text)),
        }
    }

    /// Whether `key` going down with `held` presses it. `held` may have the key itself in it.
    pub fn is_pressed(&self, key: &Key, held: &Held) -> bool {
        self.key == key.name && self.mods == Mods::of(held)
    }

    /// As the configuration writes it: `control+shift+space`.
    pub fn written(&self) -> String {
        let mods = [
            (self.mods.ctrl, "control+"),
            (self.mods.alt, "option+"),
            (self.mods.shift, "shift+"),
            (self.mods.win, "command+"),
        ];
        let mods = mods.iter().filter(|(on, _)| *on).map(|(_, name)| *name);
        mods.collect::<String>() + &self.key
    }

    /// For people: `Ctrl+Shift+Space`.
    pub fn shown(&self) -> String {
        System::HERE.chord(self.mods, &self.key)
    }
}

/// A hot key's text with its modifiers in the order the pages write them.
pub fn ordered(text: &str) -> String {
    const MODS: [&str; 4] = ["control", "option", "shift", "command"];
    let parts: Vec<&str> = text.split('+').collect();
    let mods = MODS.into_iter().filter(|one| parts.contains(one));
    let key = parts.iter().copied().filter(|part| !MODS.contains(part));
    mods.chain(key).collect::<Vec<_>>().join("+")
}

/// What the configuration file calls a hot key.
pub fn word(name: HotkeyName) -> &'static str {
    match name {
        HotkeyName::Start => "start",
        HotkeyName::Talk => "talk",
        HotkeyName::Stop => "stop",
        HotkeyName::Card => "card",
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    pub name: HotkeyName,
    /// As it was written, which the pages show in their own way.
    pub text: String,
    pub combo: Combo,
}

/// The hot keys there are, each with its keys where the configuration names none: some have none then.
pub type Usual = [(HotkeyName, Option<&'static str>)];

/// The hot keys of a configuration on `system`: `usual` with what it changes, none of them one that
/// answers a question there. One without keys is not among them.
pub fn bindings(config: &Value, usual: &Usual, system: System) -> Result<Vec<Binding>, Wording> {
    let none = serde_json::Map::new();
    let set = match &config["hotkeys"] {
        Value::Null => &none,
        Value::Object(set) => set,
        _ => return Err(say!("file.not_an_object", setting = "hotkeys")),
    };
    if let Some(name) = set
        .keys()
        .find(|key| !usual.iter().any(|(name, _)| word(*name) == key.as_str()))
    {
        return Err(say!("hotkey.unknown", name = name));
    }
    let mut all: Vec<Binding> = Vec::new();
    for (name, usual) in usual {
        let word = word(*name);
        let text = match set.get(word) {
            None => *usual,
            Some(Value::String(text)) => Some(text.as_str()),
            Some(_) => return Err(say!("hotkey.no_text", name = word)),
        };
        let Some(text) = text else { continue };
        let combo =
            Combo::read(text).map_err(|why| say!("hotkey.in_file", name = word, why = why))?;
        if all.iter().any(|binding| binding.combo == combo) || answering(system).contains(&combo) {
            return Err(say!("hotkey.twice"));
        }
        all.push(Binding {
            name: *name,
            text: text.to_string(),
            combo,
        });
    }
    Ok(all)
}

/// The hot keys of a PC, in the names the configuration file has for the keys on every system:
/// `option` is Alt, `command` the Windows key. Stop has none until the user sets one, for Escape twice
/// always stops; nor have the card's steps, which the arrow beside its Stop button opens.
pub const USUAL: [(HotkeyName, Option<&str>); 4] = [
    (HotkeyName::Start, Some("control+option+space")),
    (HotkeyName::Stop, None),
    (HotkeyName::Talk, Some("control+shift+space")),
    (HotkeyName::Card, None),
];

pub fn hotkeys(config: &Value) -> Result<Vec<Binding>, Wording> {
    bindings(config, &USUAL, System::HERE)
}

fn combo(text: &str) -> Combo {
    Combo::read(text).expect("a test reads every one")
}

/// What answers a question on a PC: yes and no.
pub fn answers() -> [Combo; 2] {
    ["control+option+return", "control+option+escape"].map(combo)
}

/// The hot keys that answer a question on `system`. A Mac's have no modifier: no hot key is one of them.
pub fn answering(system: System) -> Vec<Combo> {
    match system {
        System::Mac => Vec::new(),
        System::Windows | System::Linux => answers().into(),
    }
}

/// Combinations that nothing the agent does may press, each with a sentence on it: the system's `more`
/// and the app's own.
pub fn never(own: &[Binding], more: &[(&str, &str)]) -> Vec<(Combo, String)> {
    let system = more
        .iter()
        .map(|(keys, does)| (combo(keys), does.to_string()));
    let mut all: Vec<_> = system.collect();
    all.extend(own.iter().map(|one| {
        let does = match one.name {
            HotkeyName::Start => "opens Lighten's text field",
            HotkeyName::Stop => "stops Lighten",
            HotkeyName::Talk => "is Lighten's talk key",
            HotkeyName::Card => "opens Lighten's card",
        };
        (one.combo.clone(), format!("{} {does}", one.combo.shown()))
    }));
    let [yes, no] = answers();
    for one in [yes, no] {
        let what = format!("{} answers Lighten's question", one.shown());
        all.push((one, what));
    }
    debug_assert!(all.iter().all(|(one, _)| keys::standard(&one.key).is_ok()));
    all
}
