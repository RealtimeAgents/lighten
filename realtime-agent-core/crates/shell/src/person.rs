//! The person's own mouse and keyboard: what of it takes the machine back from the agent, and
//! what only answers it. The Mac's `UserInputFilter`, `AnswerInput`, `OwnHotkey` and `CardClick`;
//! there a tap does not say which key came, here it does.

use ra_embed::{InputKind, ShellEvent};
use ra_protocol::Micros;

use crate::combo::Combo;
use crate::plan::Mods;

/// One thing the person did, never what this program posted.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    /// The pointer moved, with a button down or not.
    Move {
        dragging: bool,
    },
    Button {
        down: bool,
    },
    Wheel,
    /// A key by its one name (`ra_protocol::keys`), or the system's number for one without.
    Key {
        name: String,
        down: bool,
        /// It is held and goes down again by itself.
        repeat: bool,
        /// The modifiers down after it.
        held: Mods,
    },
    /// Another program made it, as the system says. It takes the machine back as the person's own
    /// does, and answers nothing: a yes is the person's to say.
    Posted(Box<Input>),
}

/// The answer to a question that the keys give: yes or no, by the person's own keyboard.
pub fn answer(input: &Input, [yes, no]: &[Combo; 2]) -> Option<bool> {
    let Input::Key {
        name,
        down: true,
        repeat: false,
        held,
    } = input
    else {
        return None;
    };
    let is = |one: &Combo| one.key == *name && one.mods == *held;
    is(yes).then_some(true).or(is(no).then_some(false))
}

const PAIR_US: Micros = 1_000_000;

/// What the app has on the screen that the person may be answering.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Open {
    /// A question that has two keys and two buttons.
    pub question: bool,
    /// A paused task's Continue and End, or the answers to a question about a policy.
    pub paused: bool,
    /// The talk key listens, and Escape cancels it.
    pub listening: bool,
    /// Live is on, whose microphone the figure's Talk bubble mutes.
    pub live: bool,
    /// The app's own box, which has the keyboard until it closes.
    pub own_box: bool,
}

#[derive(Debug, Default)]
pub struct Person {
    /// Hot keys that are no taking back: the talk key's press starts a pause of its own, and the
    /// card's only switches its view.
    own: Vec<Combo>,
    /// Those that answer a question.
    answers: Vec<Combo>,
    last_escape: Option<Micros>,
}

impl Person {
    pub fn new(own: Vec<Combo>, answers: Vec<Combo>) -> Self {
        Self {
            own,
            answers,
            last_escape: None,
        }
    }

    /// What the core hears of it, if anything. `on_app` says whether the pointer is on one of this
    /// app's windows; asked only where it decides.
    pub fn did(
        &mut self,
        input: &Input,
        at: Micros,
        open: Open,
        on_app: impl FnOnce() -> bool,
    ) -> Option<ShellEvent> {
        let of = |combos: &[Combo], name: &str, held: Mods| {
            combos.iter().any(|combo| match is_modifier(name) {
                // On the way to the combination, or letting go of it.
                true => within(held, combo.mods),
                false => combo.key == name && combo.mods == held,
            })
        };
        let other = |kind| Some(ShellEvent::UserInput { kind });
        match input {
            Input::Posted(input) => self.did(input, at, open, on_app),
            Input::Move { dragging: false } => other(InputKind::PointerMove),
            Input::Move { dragging: true } | Input::Button { down: true } => {
                let answers = open.question || open.paused || open.listening || open.live;
                let own = answers && on_app();
                match own {
                    true => None,
                    false => other(InputKind::Other),
                }
            }
            // Letting go is no new act: what it lets go of was told when it went down.
            Input::Button { down: false } | Input::Key { down: false, .. } => None,
            Input::Wheel => other(InputKind::Other),
            Input::Key {
                name, repeat, held, ..
            } => {
                if name == "esc" {
                    if open.listening {
                        self.last_escape = None;
                        return None;
                    }
                    if !repeat {
                        let before = self.last_escape.replace(at);
                        if before.is_some_and(|before| at.saturating_sub(before) <= PAIR_US) {
                            self.last_escape = None;
                            return Some(ShellEvent::EscapeTwice {});
                        }
                    }
                } else if !is_modifier(name) {
                    self.last_escape = None;
                }
                // A question's keys may still be down once it is answered.
                let own = of(&self.own, name, *held)
                    || (open.question || *repeat) && of(&self.answers, name, *held);
                match own {
                    true => None,
                    false if open.own_box => other(InputKind::OwnBox),
                    false => other(InputKind::Key),
                }
            }
        }
    }
}

fn is_modifier(name: &str) -> bool {
    ["ctrl", "alt", "shift", "cmd"].contains(&name)
}

fn within(held: Mods, all: Mods) -> bool {
    (!held.ctrl || all.ctrl)
        && (!held.alt || all.alt)
        && (!held.shift || all.shift)
        && (!held.win || all.win)
}

/// An event as the system hands it over, which may have to be answered at once.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Raw {
    Move,
    Button {
        down: bool,
    },
    Wheel,
    Key {
        code: u16,
        down: bool,
    },
    /// The person's input goes unseen, or no longer does.
    Unseen(bool),
}

/// What the person holds down.
#[derive(Debug, Default)]
pub struct Down {
    buttons: u32,
    keys: Vec<u16>,
}

impl Down {
    /// The input an event is. `is_down` asks the system about a key: where another desktop had
    /// the input for a while, as after Win+L, a key came up unseen.
    /// `name_of` gives a key's one name.
    pub fn after(
        &mut self,
        raw: Raw,
        is_down: impl Fn(u16) -> bool,
        name_of: impl Fn(u16) -> String,
    ) -> Option<Input> {
        match raw {
            Raw::Move => Some(Input::Move {
                dragging: self.buttons > 0,
            }),
            Raw::Button { down } => {
                self.buttons = match down {
                    true => self.buttons + 1,
                    false => self.buttons.saturating_sub(1),
                };
                Some(Input::Button { down })
            }
            Raw::Wheel => Some(Input::Wheel),
            Raw::Key { code, down } => {
                let repeat = down && self.keys.contains(&code);
                self.keys.retain(|key| *key != code && is_down(*key));
                if down {
                    self.keys.push(code);
                }
                let names: Vec<String> = self.keys.iter().map(|code| name_of(*code)).collect();
                let has = |name: &str| names.iter().any(|held| held == name);
                Some(Input::Key {
                    name: name_of(code),
                    down,
                    repeat,
                    held: Mods {
                        ctrl: has("ctrl"),
                        alt: has("alt"),
                        shift: has("shift"),
                        win: has("cmd"),
                    },
                })
            }
            Raw::Unseen(_) => None,
        }
    }
}
