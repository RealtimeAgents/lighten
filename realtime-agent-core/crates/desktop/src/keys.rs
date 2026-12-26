//! The app's hot keys, which the system gives to whoever asked first and to nobody else.

use std::str::FromStr;

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use ra_protocol::{HotkeyName, KeyPhase};
use ra_shell::combo::{Binding, Combo};
use ra_words::{Wording, say};

pub struct HotKeys {
    manager: GlobalHotKeyManager,
    /// Those of other programs too, which are never heard of.
    all: Vec<(HotKey, HotkeyName)>,
    /// Those that another program holds, as the configuration writes them.
    pub held_by_others: Vec<String>,
}

/// A press or a release, by the system's number for the hot key.
pub type Pressed = (u32, KeyPhase);

/// From now on every press goes to `tell`. The library takes one listener, for good.
pub fn listen(tell: impl Fn(Pressed) + Send + Sync + 'static) {
    GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
        let phase = match event.state() {
            HotKeyState::Pressed => KeyPhase::Down,
            HotKeyState::Released => KeyPhase::Up,
        };
        tell((event.id(), phase));
    }));
}

/// In the library's words, whose names for keys are ours; it has none for a key of one keyboard.
pub fn hot_key(combo: &Combo) -> Option<HotKey> {
    let mods = [
        (combo.mods.ctrl, "control+"),
        (combo.mods.alt, "alt+"),
        (combo.mods.shift, "shift+"),
        (combo.mods.win, "super+"),
    ];
    let mods = mods.iter().filter(|(on, _)| *on).map(|(_, name)| *name);
    HotKey::from_str(&(mods.collect::<String>() + &combo.key)).ok()
}

impl HotKeys {
    /// Asks for them on the thread that hands the messages out.
    pub fn register(bindings: &[Binding]) -> Result<Self, Wording> {
        let manager = GlobalHotKeyManager::new()
            .map_err(|error| say!("start.no_hotkeys", why = error.to_string()))?;
        let mut all = Vec::new();
        let mut held_by_others = Vec::new();
        for one in bindings {
            let key = hot_key(&one.combo);
            if !key.is_some_and(|key| manager.register(key).is_ok()) {
                held_by_others.push(one.text.clone());
            }
            all.extend(key.map(|key| (key, one.name)));
        }
        Ok(Self {
            manager,
            all,
            held_by_others,
        })
    }

    pub fn name(&self, id: u32) -> Option<HotkeyName> {
        let found = self.all.iter().find(|(key, _)| key.id() == id);
        found.map(|(_, name)| *name)
    }
}

impl Drop for HotKeys {
    fn drop(&mut self) {
        for (key, _) in &self.all {
            // One that was not given, or that the system has taken back, is as good as given back.
            let _ = self.manager.unregister(*key);
        }
    }
}
