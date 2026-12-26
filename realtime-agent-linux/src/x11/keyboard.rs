//! Which key is which: the core's names of keys, and the server's numbers for them under the
//! keyboard layouts the person has. Ctrl+C is the key that types c, on every layout.

use ra_protocol::keys;
use ra_shell::combo::answers;
use ra_shell::plan::{Key, KeyMap};
use x11rb::connection::Connection;
use x11rb::protocol::xkb::{ConnectionExt as _, ID};
use x11rb::protocol::xproto::{ConnectionExt as _, GrabMode, KeyButMask, ModMask};
use x11rb::rust_connection::RustConnection;
use xkeysym::{Keysym, key};

use super::{input, server};

/// The keys that have a name, with the meanings (keysyms) that a key with it can have; the first is
/// the one that is pressed for it.
const NAMED: [(&str, &[u32]); 38] = [
    ("ctrl", &[key::Control_L, key::Control_R]),
    ("alt", &[key::Alt_L, key::Alt_R, key::Meta_L, key::Meta_R]),
    ("shift", &[key::Shift_L, key::Shift_R]),
    ("cmd", &[key::Super_L, key::Super_R]),
    ("altgr", &[key::ISO_Level3_Shift, key::Mode_switch]),
    ("enter", &[key::Return, key::KP_Enter]),
    ("tab", &[key::Tab]),
    ("esc", &[key::Escape]),
    ("space", &[key::space]),
    ("backspace", &[key::BackSpace]),
    ("delete", &[key::Delete]),
    ("forwarddelete", &[key::Delete]),
    ("up", &[key::Up]),
    ("down", &[key::Down]),
    ("left", &[key::Left]),
    ("right", &[key::Right]),
    ("home", &[key::Home]),
    ("end", &[key::End]),
    ("pageup", &[key::Prior]),
    ("pagedown", &[key::Next]),
    ("insert", &[key::Insert]),
    ("menu", &[key::Menu]),
    ("capslock", &[key::Caps_Lock]),
    ("f1", &[key::F1]),
    ("f2", &[key::F2]),
    ("f3", &[key::F3]),
    ("f4", &[key::F4]),
    ("f5", &[key::F5]),
    ("f6", &[key::F6]),
    ("f7", &[key::F7]),
    ("f8", &[key::F8]),
    ("f9", &[key::F9]),
    ("f10", &[key::F10]),
    ("f11", &[key::F11]),
    ("f12", &[key::F12]),
    ("ctrl", &[key::Control_R]),
    ("shift", &[key::Shift_R]),
    ("alt", &[key::Alt_R]),
];

/// The keys the computer itself takes.
const SYSTEM: [(&str, u32); 8] = [
    ("volumeup", key::XF86_AudioRaiseVolume),
    ("volumedown", key::XF86_AudioLowerVolume),
    ("mute", key::XF86_AudioMute),
    ("playpause", key::XF86_AudioPlay),
    ("nexttrack", key::XF86_AudioNext),
    ("previoustrack", key::XF86_AudioPrev),
    ("brightnessup", key::XF86_MonBrightnessUp),
    ("brightnessdown", key::XF86_MonBrightnessDown),
];

/// What each key means, as it is now.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    /// The number of the first key.
    pub first: u8,
    /// So many meanings for each key: by itself and with Shift in the first layout, the same in
    /// the second, and then those with AltGr.
    pub each: usize,
    pub meanings: Vec<u32>,
    /// Which of the person's layouts is on, from 0.
    pub group: usize,
    /// Caps Lock is on.
    pub capitals: bool,
}

impl Layout {
    /// None when the server does not say.
    pub fn now(connection: &RustConnection) -> Option<Self> {
        let setup = connection.setup();
        let (first, last) = (setup.min_keycode, setup.max_keycode);
        let asked = connection
            .get_keyboard_mapping(first, last - first + 1)
            .ok()?;
        let root = setup.roots.first()?.root;
        let state = connection.query_pointer(root).ok()?;
        let group = connection.xkb_use_extension(1, 0).ok()?.reply().ok();
        let group = group.and_then(|_| {
            let state = connection.xkb_get_state(ID::USE_CORE_KBD.into()).ok()?;
            Some(u8::from(state.reply().ok()?.group))
        });
        let map = asked.reply().ok()?;
        Some(Self {
            first,
            each: map.keysyms_per_keycode.into(),
            meanings: map.keysyms,
            group: group.unwrap_or(0).into(),
            capitals: state.reply().ok()?.mask.contains(KeyButMask::LOCK),
        })
    }

    fn keys(&self) -> impl Iterator<Item = (u8, &[u32])> {
        let keys = self.meanings.chunks_exact(self.each.max(1));
        (self.first..=u8::MAX).zip(keys)
    }

    /// The same with nothing on these keys: they were lent a character, and may have another by now.
    pub fn without(mut self, lent: impl Iterator<Item = u8>) -> Self {
        for code in lent {
            let from = usize::from(code.saturating_sub(self.first)) * self.each;
            if let Some(meanings) = self.meanings.get_mut(from..from + self.each) {
                meanings.fill(key::NoSymbol);
            }
        }
        self
    }

    /// The key that means this in one of the places `at` of its list.
    fn find(&self, meaning: u32, at: &[usize]) -> Option<u8> {
        let mut found = at.iter().filter_map(|at| {
            let mut keys = self.keys();
            keys.find(|(_, all)| all.get(*at) == Some(&meaning))
        });
        found.next().map(|(code, _)| code)
    }

    /// The key that has this name on it, whatever layout is on.
    fn named(&self, meanings: &[u32]) -> Option<u8> {
        let any: Vec<usize> = (0..self.each).collect();
        meanings.iter().find_map(|one| self.find(*one, &any))
    }

    /// How a character is typed in the layout that is on: its key, and whether with Shift.
    pub fn types(&self, letter: char) -> Option<(u8, bool)> {
        let meaning = Keysym::from_char(letter).raw();
        let own = self.group * 2;
        // The server lists what follows the first two layouts in an order of its own.
        if self.group > 1 {
            return None;
        }
        let plain = self.find(meaning, &[own]).map(|code| (code, false));
        let (code, shift) =
            plain.or_else(|| self.find(meaning, &[own + 1]).map(|code| (code, true)))?;
        // Caps Lock turns the two around, for letters only.
        Some((code, shift != (self.capitals && letter.is_alphabetic())))
    }

    /// The keys that mean nothing: one of them can be given any character.
    pub fn spare(&self) -> Vec<u8> {
        let nothing = |(_, all): &(u8, &[u32])| all.iter().all(|one| *one == key::NoSymbol);
        let spare = self.keys().filter(nothing);
        // The last ones first: the first few numbers are keys that some keyboards have.
        let mut spare: Vec<u8> = spare.map(|(code, _)| code).collect();
        spare.reverse();
        spare
    }

    /// The keys pressed for a name of the core's.
    pub fn press(&self, name: &str) -> Result<Vec<Key>, String> {
        let key = |name: &str, code: u8| Key {
            name: name.into(),
            code: code.into(),
        };
        if let Some((_, meanings)) = NAMED.iter().find(|(known, _)| *known == name) {
            let code = self.named(meanings);
            let code = code.ok_or_else(|| format!("this keyboard has no key {name}"))?;
            return Ok(vec![key(name, code)]);
        }
        if name == "fn" {
            return Err("a PC's fn key works inside its keyboard and cannot be pressed".into());
        }
        let mut letters = name.chars();
        let (Some(letter), None) = (letters.next(), letters.next()) else {
            return Err(format!("this keyboard has no key {name}"));
        };
        let meaning = Keysym::from_char(letter).raw();
        // By itself in the layout that is on, else in another one of the person's: a program
        // looks a shortcut up in all of them.
        let own = self.group * 2;
        if let Some(code) = self.find(meaning, &[own, 0, 2]) {
            return Ok(vec![key(name, code)]);
        }
        let shift = self.named(&[key::Shift_L, key::Shift_R]);
        match (self.find(meaning, &[own + 1, 1, 3]), shift) {
            (Some(code), Some(shift)) => Ok(vec![key("shift", shift), key(name, code)]),
            _ => Err(format!(
                "no key of this keyboard types {name}; it can be typed as text"
            )),
        }
    }

    /// A key's one name; the server's number for one that has none.
    pub fn name_of(&self, code: u16) -> String {
        let all = u8::try_from(code).ok().and_then(|code| {
            let mut keys = self.keys();
            keys.find(|(one, _)| *one == code)
        });
        let all = all.map_or(&[][..], |(_, all)| all);
        let known = |meaning: &u32| {
            let system = SYSTEM.iter().find(|(_, one)| one == meaning);
            let named = || NAMED.iter().find(|(_, all)| all.contains(meaning));
            system
                .map(|(name, _)| *name)
                .or_else(|| named().map(|(name, _)| *name))
        };
        if let Some(name) = all.iter().find_map(known) {
            return name.into();
        }
        // The one a shortcut is known by: a Latin letter, where one of the layouts has it.
        let letters = || {
            (0..all.len())
                .step_by(2)
                .filter_map(|at| Keysym::new(all[at]).key_char())
        };
        let letter = letters().find(char::is_ascii).or_else(|| letters().next());
        match letter {
            Some(letter) if letter > ' ' => letter.to_lowercase().collect(),
            _ => format!("key {code}"),
        }
    }
}

/// The two keys that answer a question, kept from the program in front while one is on the screen:
/// there Ctrl+Alt+Enter would be a line end. They are heard all the same ([`super::person`]).
pub struct Answers(RustConnection);

impl Answers {
    /// None where another program holds them: then they go to the program in front too.
    pub fn hold() -> Option<Self> {
        let (x, screen) = super::connect().ok()?;
        let root = x.setup().roots[screen].root;
        let layout = Layout::now(&x)?;
        for combo in answers() {
            let code = u8::try_from(layout.press(&combo.key).ok()?.last()?.code).ok()?;
            let mods = [
                (combo.mods.ctrl, ModMask::CONTROL),
                (combo.mods.alt, ModMask::M1),
                (combo.mods.shift, ModMask::SHIFT),
                (combo.mods.win, ModMask::M4),
            ];
            let mods = mods.into_iter().filter(|(on, _)| *on);
            let mods = mods.fold(ModMask::from(0_u16), |all, (_, one)| all | one);
            // With Caps Lock and Num Lock on or off.
            for locks in [
                ModMask::from(0_u16),
                ModMask::LOCK,
                ModMask::M2,
                ModMask::LOCK | ModMask::M2,
            ] {
                let grab = GrabMode::ASYNC;
                x.grab_key(false, root, mods | locks, code, grab, grab)
                    .ok()?;
            }
        }
        x.get_input_focus().ok()?.reply().ok()?;
        Some(Self(x))
    }
}

impl Drop for Answers {
    fn drop(&mut self) {
        // The server lets go of them with the connection; one that is pressed now stays held back
        // until it comes up.
        let _ = self.0.flush();
    }
}

fn now() -> Result<Layout, String> {
    let layout = Layout::now(&server().connection);
    layout.ok_or_else(|| "the X server does not say which keys there are".into())
}

pub struct Keyboard;

impl KeyMap for Keyboard {
    /// An action's keys are looked up before anything is asked about it: waited for a text here, what
    /// they would press is judged after the wait and not before it.
    fn keys(&self, name: &str) -> Result<Vec<Key>, String> {
        input::text_is_taken_in();
        now()?.press(name)
    }

    fn one_by_one(&self) -> bool {
        true
    }

    fn text_is_taken_in_ms(&self) -> Option<u32> {
        Some(input::TAKEN_IN.as_millis() as u32)
    }

    fn system(&self, name: &str) -> Option<Result<Key, String>> {
        keys::is_system(name).then(|| {
            let known = SYSTEM.iter().find(|(known, _)| *known == name);
            let (_, meaning) = known.ok_or_else(|| format!("no keyboard here has a key {name}"))?;
            let code = now()?.named(&[*meaning]);
            let code = code.ok_or_else(|| format!("this keyboard has no key {name}"))?;
            Ok(Key {
                name: name.into(),
                code: code.into(),
            })
        })
    }
}
