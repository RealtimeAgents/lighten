//! The mouse and the keyboard as this program posts them (XTEST). X11 does not say in an event
//! which program made it: each is written down before it is posted, for [`super::person`] to know
//! it by.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use ra_protocol::{Button, Point};
use ra_shell::plan::Step;
use ra_shell::poster::EventSink;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ConnectionExt as _, KEY_PRESS_EVENT,
    KEY_RELEASE_EVENT, KeyButMask, MOTION_NOTIFY_EVENT,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use xkeysym::{Keysym, key};

use super::keyboard::Layout;
use super::let_go::LetGo;
use super::{desktop, displays, said, server};

/// An event as the server is asked for it and as it tells of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Move,
    /// By the mouse's own number for it: 1 to 3 are its buttons, 4 to 7 the wheel's ways.
    Button {
        number: u8,
        down: bool,
    },
    Key {
        code: u8,
        down: bool,
    },
}

/// This program's own events that the server has not told of yet.
static OWN: Mutex<VecDeque<(Event, Instant)>> = Mutex::new(VecDeque::new());
/// The server tells of an event at once. One it never told of is no longer waited for, or it would
/// hide one of the person's.
const TOLD_WITHIN: Duration = Duration::from_secs(1);

fn own() -> MutexGuard<'static, VecDeque<(Event, Instant)>> {
    OWN.lock().expect("no holder panics")
}

/// Whether an event that some program posted is this one's: each is, once.
pub fn is_own(event: Event) -> bool {
    let mut own = own();
    own.retain(|(_, at)| at.elapsed() < TOLD_WITHIN);
    let place = own.iter().position(|(one, _)| *one == event);
    place.is_some_and(|place| own.remove(place).is_some())
}

/// Posts them in their order, or says why the server did not take them.
fn send(events: &[Event], at: Point) -> Result<(), String> {
    let x = server();
    let [px, py] = at.map(|side| side.floor() as i16);
    for event in events {
        // The server tells nobody of a move to where the pointer is: waited for, it would hide the
        // person's next one.
        if *event == Event::Move && desktop::pointer() == [px, py].map(f64::from) {
            continue;
        }
        let (kind, detail, [px, py]) = match *event {
            Event::Move => (MOTION_NOTIFY_EVENT, 0, [px, py]),
            Event::Button { number, down: true } => (BUTTON_PRESS_EVENT, number, [0, 0]),
            Event::Button { number, .. } => (BUTTON_RELEASE_EVENT, number, [0, 0]),
            Event::Key { code, down: true } => (KEY_PRESS_EVENT, code, [0, 0]),
            Event::Key { code, .. } => (KEY_RELEASE_EVENT, code, [0, 0]),
        };
        own().push_back((*event, Instant::now()));
        let posted = x
            .connection
            .xtest_fake_input(kind, detail, 0, x.root, px, py, 0);
        posted.map_err(said)?;
    }
    // Its answer comes once the events before it are done.
    let done = x.connection.get_input_focus().map_err(said)?.reply();
    done.map(drop).map_err(said)
}

/// The number of the mouse's own button that makes a click of this kind: a left hand may have them
/// swapped.
fn number(which: Button) -> u8 {
    let means = match which {
        Button::Left => 1,
        Button::Middle => 2,
        Button::Right => 3,
    };
    let map = server().connection.get_pointer_mapping().ok();
    let map = map.and_then(|asked| asked.reply().ok()).map(|got| got.map);
    let place = map.and_then(|map| map.iter().position(|one| *one == means));
    place.map_or(means, |place| place as u8 + 1)
}

/// A key without a meaning that was given one, and when it was last pressed.
struct Lent {
    code: u8,
    letter: char,
    used: Instant,
}

/// A program looks a key up when it hears of it, which is a moment later: until then the key keeps
/// its meaning.
const LOOKED_UP: Duration = Duration::from_millis(800);
/// A program that hears of a key's new meaning reads the keyboard again.
const LEARNS: Duration = Duration::from_millis(12);

/// So long the keyboard is taken to be as it was.
const FRESH: Duration = Duration::from_millis(100);
/// How long an action waits for the person's keys to come up at most.
const HANDS_OFF: Duration = Duration::from_millis(1500);

/// When a character was typed last, until a key was pressed or looked up after it.
static TYPED: Mutex<Option<Instant>> = Mutex::new(None);
/// So long an app may be busy with a text: GTK's dialog to save a file, which looks for the folder
/// that was typed, takes no Enter for 0.1 to 0.2 seconds.
pub(super) const TAKEN_IN: Duration = Duration::from_millis(300);

/// Waits until the app has taken in the text that was typed last; at once where a key came after it.
pub(super) fn text_is_taken_in() {
    let typed = TYPED.lock().expect("no holder panics").take();
    if let Some(at) = typed {
        std::thread::sleep(TAKEN_IN.saturating_sub(at.elapsed()));
    }
}

/// The real mouse and keyboard.
#[derive(Default)]
pub struct Mouse {
    lent: Vec<Lent>,
    /// This program's own keys that are down.
    down: Vec<u8>,
    /// The keyboard as it was a moment ago: a text is many characters.
    layout: Option<(Layout, Instant)>,
    /// Since when a key of the person's is waited for to come up.
    waits: Option<Instant>,
    /// The program that lets go of what is down when this one is killed, or why it did not start:
    /// then nothing is posted.
    let_go: Option<Result<LetGo, String>>,
}

impl Mouse {
    /// With the helper beside it.
    pub fn guarded() -> Self {
        Self {
            lent: Vec::new(),
            down: Vec::new(),
            layout: None,
            waits: None,
            let_go: Some(LetGo::start()),
        }
    }

    fn helper(&mut self) -> Result<Option<&mut LetGo>, String> {
        let helper = self.let_go.as_mut().map(Result::as_mut);
        helper.transpose().map_err(|why| why.clone())
    }

    /// Whether a key of the person's is still down that would be a part of what is pressed now: the
    /// Ctrl+Alt of the answer that let this action happen.
    fn has_hands_on(&self) -> bool {
        // The last two are Super and AltGr.
        let held = KeyButMask::SHIFT
            | KeyButMask::CONTROL
            | KeyButMask::MOD1
            | KeyButMask::MOD4
            | KeyButMask::MOD5;
        self.down.is_empty() && desktop::holds(held)
    }

    /// The keyboard without the keys that are lent: what these mean, `lent` alone knows.
    fn layout(&mut self) -> Result<Layout, String> {
        let known = self.layout.take();
        let known = known.filter(|(_, at)| at.elapsed() < FRESH);
        let now = || Some((Layout::now(&server().connection)?, Instant::now()));
        let known = known.or_else(now);
        let known = known.ok_or("the X server does not say which keys there are")?;
        let layout = known.0.clone();
        self.layout = Some(known);
        Ok(layout.without(self.lent.iter().map(|one| one.code)))
    }

    /// How long a character that is on no key has to wait for one: until the key that was lent
    /// another longest ago has been looked up.
    fn waits_for_a_key(&mut self, text: &str) -> Option<Duration> {
        let layout = self.layout().ok()?;
        let is_lent = |letter: char| self.lent.iter().any(|one| one.letter == letter);
        let needs = |letter: &char| layout.types(*letter).is_none() && !is_lent(*letter);
        let needs = text.chars().filter(needs).count();
        let taken = |code: &u8| self.lent.iter().any(|one| one.code == *code);
        let free = layout.spare().iter().filter(|code| !taken(code)).count();
        let oldest = self.lent.iter().map(|one| one.used).min()?;
        let left = LOOKED_UP.saturating_sub(oldest.elapsed());
        (needs > free && !left.is_zero()).then_some(left)
    }

    fn press(&mut self, events: &[Event], at: Point) -> Result<(), String> {
        if events.iter().any(|one| one.is_down() == Some(true)) && self.has_hands_on() {
            // The next one is waited for anew.
            self.waits = None;
            return Err("the user still holds Ctrl, Alt, AltGr, Shift or Super down".into());
        }
        for event in events {
            match *event {
                Event::Key { code, down: true } => self.down.push(code),
                Event::Key { code, .. } => self.down.retain(|one| *one != code),
                _ => {}
            }
        }
        if let Some(helper) = self.helper()? {
            // Before what goes down does, and after what goes up has: killed between the two, it is
            // let go of once too often and not once too rarely.
            let down: Vec<&Event> = events
                .iter()
                .filter(|one| one.is_down() == Some(true))
                .collect();
            helper.note(&down)?;
        }
        send(events, at)?;
        if let Some(helper) = self.helper()? {
            let up: Vec<&Event> = events
                .iter()
                .filter(|one| one.is_down() == Some(false))
                .collect();
            helper.note(&up)?;
        }
        Ok(())
    }

    /// A key that types `letter` from now on: one that means nothing on this keyboard.
    fn lend(&mut self, letter: char, layout: &Layout) -> Result<u8, String> {
        if let Some(lent) = self.lent.iter_mut().find(|one| one.letter == letter) {
            lent.used = Instant::now();
            return Ok(lent.code);
        }
        let taken = |code: &u8| self.lent.iter().any(|one| one.code == *code);
        let spare = layout.spare().into_iter().find(|code| !taken(code));
        let code = match spare {
            Some(code) => code,
            None => {
                let oldest = (0..self.lent.len()).min_by_key(|at| self.lent[*at].used);
                let oldest = oldest
                    .ok_or("every key of this keyboard has a meaning: none is left to type with")?;
                self.lent.remove(oldest).code
            }
        };
        if let Some(helper) = self.helper()? {
            helper.lent(code)?;
        }
        let x = server();
        let meaning = Keysym::from_char(letter).raw();
        let given = x
            .connection
            .change_keyboard_mapping(1, code, 2, &[meaning, meaning]);
        given.map_err(said)?.check().map_err(said)?;
        std::thread::sleep(LEARNS);
        self.lent.push(Lent {
            code,
            letter,
            used: Instant::now(),
        });
        Ok(code)
    }

    fn write(&mut self, text: &str) -> Result<(), String> {
        let layout = self.layout()?;
        let shift = layout
            .press("shift")
            .ok()
            .and_then(|keys| keys.first()?.code.try_into().ok());
        for letter in text.chars() {
            let (code, with) = match (layout.types(letter), shift) {
                (Some((code, false)), _) => (code, None),
                (Some((code, true)), Some(shift)) => (code, Some(shift)),
                _ => (self.lend(letter, &layout)?, None),
            };
            let key = |code: u8, down: bool| Event::Key { code, down };
            let mut events = vec![key(code, true), key(code, false)];
            if let Some(shift) = with {
                events.insert(0, key(shift, true));
                events.push(key(shift, false));
            }
            self.press(&events, [0.0; 2])?;
            *TYPED.lock().expect("no holder panics") = Some(Instant::now());
        }
        Ok(())
    }
}

impl Drop for Mouse {
    /// The keys mean nothing again. The helper does so for a program that is killed.
    fn drop(&mut self) {
        let lent: Vec<u8> = self.lent.iter().map(|one| one.code).collect();
        if !lent.is_empty() {
            let _ = give_back(&[], &lent);
        }
    }
}

impl Event {
    /// Whether it leaves something down or lets go of it; none for a move.
    fn is_down(self) -> Option<bool> {
        match self {
            Self::Move => None,
            Self::Button { down, .. } | Self::Key { down, .. } => Some(down),
        }
    }
}

impl EventSink for Mouse {
    fn pointer(&self) -> Point {
        desktop::pointer()
    }

    fn not_yet(&mut self, step: &Step) -> Option<Duration> {
        let puts_down = matches!(
            step,
            Step::ButtonDown { .. }
                | Step::Scroll { .. }
                | Step::KeyDown(_)
                | Step::SystemKey(_)
                | Step::Text(_)
        );
        if puts_down && self.has_hands_on() {
            let since = *self.waits.get_or_insert_with(Instant::now);
            // After that the event itself is refused.
            let left = HANDS_OFF.saturating_sub(since.elapsed());
            return (!left.is_zero()).then_some(left);
        }
        self.waits = None;
        match step {
            Step::Text(text) => self.waits_for_a_key(text),
            _ => None,
        }
    }

    fn post(&mut self, step: &Step) -> Result<(), String> {
        let button = |which: &Button, down| Event::Button {
            number: number(*which),
            down,
        };
        let code = |key: &ra_shell::plan::Key| {
            u8::try_from(key.code).map_err(|_| format!("the X server has no key {}", key.code))
        };
        let moves = |at: &Point| {
            let screen = displays::screen();
            let [w, h] = [screen.w, screen.h];
            [at[0].clamp(0.0, w - 1.0), at[1].clamp(0.0, h - 1.0)]
        };
        match step {
            Step::Move(at) | Step::Drag(at, _) => self.press(&[Event::Move], moves(at)),
            Step::ButtonDown {
                button: which, at, ..
            } => self.press(&[Event::Move, button(which, true)], moves(at)),
            Step::ButtonUp {
                button: which, at, ..
            } => self.press(&[Event::Move, button(which, false)], moves(at)),
            Step::Scroll { at, dx, dy } => {
                let turns = |count: i32, less: u8, more: u8| {
                    let number = if count < 0 { less } else { more };
                    let turn = [true, false].map(|down| Event::Button { number, down });
                    std::iter::repeat_n(turn, count.unsigned_abs() as usize).flatten()
                };
                let mut events = vec![Event::Move];
                events.extend(turns(*dy, 4, 5));
                events.extend(turns(*dx, 6, 7));
                self.press(&events, moves(at))
            }
            Step::KeyDown(one) => {
                *TYPED.lock().expect("no holder panics") = None;
                let (code, down) = (code(one)?, true);
                self.press(&[Event::Key { code, down }], [0.0; 2])
            }
            Step::KeyUp(one) => self.press(
                &[Event::Key {
                    code: code(one)?,
                    down: false,
                }],
                [0.0; 2],
            ),
            Step::SystemKey(one) => {
                let code = code(one)?;
                self.press(
                    &[true, false].map(|down| Event::Key { code, down }),
                    [0.0; 2],
                )
            }
            Step::Text(text) => self.write(text),
            Step::Wait { .. } => Ok(()),
        }
    }
}

/// Lets go of these on a connection of its own, and takes the meaning from the keys that were lent
/// one: at the end, and in [`super::let_go`] once this program is gone.
pub(super) fn give_back(down: &[Event], lent: &[u8]) -> Result<(), String> {
    let (connection, screen) = super::connect()?;
    let root = connection.setup().roots[screen].root;
    for event in down {
        let (kind, detail) = match *event {
            Event::Move => continue,
            Event::Button { number, .. } => (BUTTON_RELEASE_EVENT, number),
            Event::Key { code, .. } => (KEY_RELEASE_EVENT, code),
        };
        let up = connection.xtest_fake_input(kind, detail, 0, root, 0, 0, 0);
        up.map_err(said)?;
    }
    for code in lent {
        let none = [key::NoSymbol; 2];
        connection
            .change_keyboard_mapping(1, *code, 2, &none)
            .map_err(said)?;
    }
    connection
        .get_input_focus()
        .map_err(said)?
        .reply()
        .map(drop)
        .map_err(said)
}
