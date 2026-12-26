//! Which key is which: the core's names of keys, and the system's virtual key codes. A code says
//! what a key means and not where it is, so Ctrl+C is Ctrl+C on every layout.

use ra_protocol::keys;
use ra_shell::plan::{Key, KeyMap};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayout, HKL, MAPVK_VK_TO_CHAR, MAPVK_VK_TO_VSC_EX, MapVirtualKeyExW, VkKeyScanExW,
};

use crate::desktop::Window;

const CTRL: u16 = 0x11;
const ALT: u16 = 0x12;
const SHIFT: u16 = 0x10;

/// The keys that have a name; a name for two codes has first the one that is pressed for it.
const NAMED: [(&str, u16); 41] = [
    ("ctrl", CTRL),
    ("ctrl", 0xA2),
    ("ctrl", 0xA3),
    ("alt", ALT),
    ("alt", 0xA4),
    ("alt", 0xA5),
    ("shift", SHIFT),
    ("shift", 0xA0),
    ("shift", 0xA1),
    ("cmd", 0x5B),
    ("cmd", 0x5C),
    ("enter", 0x0D),
    ("tab", 0x09),
    ("esc", 0x1B),
    ("space", 0x20),
    ("backspace", 0x08),
    ("delete", 0x2E),
    ("forwarddelete", 0x2E),
    ("up", 0x26),
    ("down", 0x28),
    ("left", 0x25),
    ("right", 0x27),
    ("home", 0x24),
    ("end", 0x23),
    ("pageup", 0x21),
    ("pagedown", 0x22),
    ("f1", 0x70),
    ("f2", 0x71),
    ("f3", 0x72),
    ("f4", 0x73),
    ("f5", 0x74),
    ("f6", 0x75),
    ("f7", 0x76),
    ("f8", 0x77),
    ("f9", 0x78),
    ("f10", 0x79),
    ("f11", 0x7A),
    ("f12", 0x7B),
    ("insert", 0x2D),
    ("menu", 0x5D),
    ("capslock", 0x14),
];

/// The keys the computer itself takes.
const SYSTEM: [(&str, u16); 6] = [
    ("volumeup", 0xAF),
    ("volumedown", 0xAE),
    ("mute", 0xAD),
    ("playpause", 0xB3),
    ("nexttrack", 0xB0),
    ("previoustrack", 0xB1),
];

fn code(table: &[(&str, u16)], name: &str) -> Option<u16> {
    let found = table.iter().find(|(known, _)| *known == name);
    found.map(|(_, code)| *code)
}

/// The keyboard layout of the window in front: each program has its own.
fn layout() -> HKL {
    let thread = Window::front().map_or(0, Window::thread);
    // SAFETY: it reads a thread's layout; 0 is this one.
    unsafe { GetKeyboardLayout(thread) }
}

pub struct Keyboard;

impl KeyMap for Keyboard {
    fn keys(&self, name: &str) -> Result<Vec<Key>, String> {
        let key = |name: &str, code| Key {
            name: name.into(),
            code,
        };
        if let Some(code) = code(&NAMED, name) {
            return Ok(vec![key(name, code)]);
        }
        if name == "fn" {
            return Err("a PC's fn key works inside its keyboard and cannot be pressed".into());
        }
        let mut letters = name.chars();
        let (Some(letter), None) = (letters.next(), letters.next()) else {
            return Err(format!("this keyboard has no key {name}"));
        };
        if letter.is_ascii_alphanumeric() {
            return Ok(vec![key(name, letter.to_ascii_uppercase() as u16)]);
        }
        let none = || format!("no key of this keyboard types {name}; it can be typed as text");
        let mut unit = [0; 2];
        let [unit] = *letter.encode_utf16(&mut unit) else {
            return Err(none());
        };
        // SAFETY: it reads the layout's tables.
        let found = unsafe { VkKeyScanExW(unit, layout()) };
        let [code, with] = (found as u16).to_le_bytes();
        // -1 for a character without a key; the last bits are other shifts than these three.
        if found == -1 || with & !7 != 0 {
            return Err(none());
        }
        let held = [(1, "shift", SHIFT), (2, "ctrl", CTRL), (4, "alt", ALT)];
        let held = held.into_iter().filter(|(bit, ..)| with & bit != 0);
        let mut all: Vec<Key> = held.map(|(_, name, code)| key(name, code)).collect();
        all.push(key(name, code.into()));
        Ok(all)
    }

    fn system(&self, name: &str) -> Option<Result<Key, String>> {
        keys::is_system(name).then(|| match code(&SYSTEM, name) {
            Some(code) => Ok(Key {
                name: name.into(),
                code,
            }),
            None => Err(format!(
                "Windows has no key {name}; its quick settings have it"
            )),
        })
    }
}

/// A key's one name; the system's number for one that has none.
pub fn name_of(code: u16) -> String {
    let known = NAMED
        .iter()
        .chain(&SYSTEM)
        .find(|(_, known)| *known == code);
    if let Some((name, _)) = known {
        return (*name).into();
    }
    // SAFETY: it reads the layout's tables. A dead key has the highest bit set.
    let letter = unsafe { MapVirtualKeyExW(code.into(), MAPVK_VK_TO_CHAR, Some(layout())) };
    match char::from_u32(letter & 0x7FFF_FFFF) {
        Some(letter) if letter > ' ' => letter.to_lowercase().collect(),
        _ => format!("key {code}"),
    }
}

/// Where a key is on the keyboard, for programs that read that, as games do: its scan code, and
/// whether it is one of the keys that came with the larger keyboards.
pub fn place(code: u16) -> (u16, bool) {
    // SAFETY: it reads the layout's tables.
    let scan = unsafe { MapVirtualKeyExW(code.into(), MAPVK_VK_TO_VSC_EX, None) } as u16;
    // The system names the ones on the number pad for these: the keys of their own are "extended".
    const OWN: [u16; 11] = [
        0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x2D, 0x2E, 0x5D,
    ];
    let extended = scan & 0xFF00 == 0xE000 || scan & 0xFF00 == 0xE100 || OWN.contains(&code);
    (scan & 0xFF, extended)
}
