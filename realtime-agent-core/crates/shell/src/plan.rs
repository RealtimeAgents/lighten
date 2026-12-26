//! An action as the low-level steps that carry it out. Nothing here posts an event. Modifiers are keys
//! that go down and up around what is pressed with them; a system whose events carry them (the Mac)
//! has its sink work out which are down.

use ra_protocol::{Action, Button, Geometry, Point, is_line_end};
use serde::Deserialize;
use unicode_segmentation::UnicodeSegmentation;

use crate::place::{Shows, distance};

/// A key as the system's keyboard knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    /// Its one name (`ra_protocol::keys`), for receipts and questions.
    pub name: String,
    /// The system's number for it.
    pub code: u16,
}

/// The system's keyboard: which key is which.
pub trait KeyMap: Send + Sync {
    /// The keys that are pressed for `name`, in the order they go down: one, or for a character
    /// that is not on a key by itself the modifiers that type it and then its key. An error says
    /// why there is none.
    fn keys(&self, name: &str) -> Result<Vec<Key>, String>;
    /// The keys that are pressed together for these names, where one may stand for another key beside
    /// the others.
    fn chord(&self, names: &[String]) -> Result<Vec<Key>, String> {
        let each: Result<Vec<_>, _> = names.iter().map(|name| self.keys(name)).collect();
        Ok(each?.concat())
    }
    /// A key the computer itself takes, such as the volume's; `None` for a name of another kind.
    fn system(&self, name: &str) -> Option<Result<Key, String>>;
    /// Whether a text is posted a character at a time. A system that takes a piece of it at once is
    /// done before anybody could stop it; one that takes strokes of keys is not.
    fn one_by_one(&self) -> bool {
        false
    }
    /// So long an app may be busy with a text and takes no Enter, in milliseconds.
    fn text_is_taken_in_ms(&self) -> Option<u32> {
        None
    }
}

/// One thing a poster does: post one event, or wait. Points are places on the screen.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// The pointer moves with no button down.
    Move(Point),
    /// The pointer moves with a button down.
    Drag(Point, Button),
    /// `click` counts the presses of a multiple click from 1.
    ButtonDown {
        button: Button,
        at: Point,
        click: u8,
    },
    ButtonUp {
        button: Button,
        at: Point,
        click: u8,
    },
    /// The wheel turns by whole lines: positive is right and down.
    Scroll {
        at: Point,
        dx: i32,
        dy: i32,
    },
    KeyDown(Key),
    KeyUp(Key),
    /// A key the computer itself takes goes down and up at once: it is never left down.
    SystemKey(Key),
    /// A piece of text of at most 20 UTF-16 units, typed as itself whatever the keyboard layout.
    Text(String),
    Wait {
        ms: u32,
    },
}

/// The steps of a round, in order, done `rounds` times.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub steps: Vec<Step>,
    pub rounds: u32,
    pub between_rounds_ms: u32,
}

impl From<Vec<Step>> for Plan {
    fn from(steps: Vec<Step>) -> Self {
        Self {
            steps,
            rounds: 1,
            between_rounds_ms: 0,
        }
    }
}

impl Plan {
    /// The same after more of its text was typed: with the wait between two pieces of one.
    pub fn after_text(mut self) -> Self {
        let ms = pacing::BETWEEN_TEXT_MS;
        self.steps.insert(0, Step::Wait { ms });
        self
    }

    /// Every step of every round, with the waits between the rounds.
    pub fn count(&self) -> u64 {
        u64::from(self.rounds) * (self.steps.len() as u64 + 1) - 1
    }

    pub fn step(&self, index: u64) -> Step {
        let place = (index % (self.steps.len() as u64 + 1)) as usize;
        let between = Step::Wait {
            ms: self.between_rounds_ms,
        };
        self.steps.get(place).cloned().unwrap_or(between)
    }

    /// How many characters (Unicode scalar values) of the text this plan types its first `steps`
    /// steps type. A line end and a tab are keys.
    pub fn characters(&self, steps: u64) -> u64 {
        let first = usize::try_from(steps).unwrap_or(usize::MAX);
        let typed = self.steps.iter().take(first).map(|step| match step {
            Step::Text(chunk) => chunk.chars().count(),
            Step::KeyDown(_) => 1,
            _ => 0,
        });
        typed.sum::<usize>() as u64
    }

    pub fn uses_pointer(&self) -> bool {
        self.steps.iter().any(|step| {
            !matches!(
                step,
                Step::KeyDown(_)
                    | Step::KeyUp(_)
                    | Step::SystemKey(_)
                    | Step::Text(_)
                    | Step::Wait { .. }
            )
        })
    }

    pub fn uses_keys(&self) -> bool {
        self.steps
            .iter()
            .any(|step| matches!(step, Step::KeyDown(_) | Step::KeyUp(_) | Step::Text(_)))
    }

    /// Whether a key goes down in it, in a text too: any may take the keyboard elsewhere.
    pub fn presses_keys(&self) -> bool {
        self.steps
            .iter()
            .any(|step| matches!(step, Step::KeyDown(_)))
    }

    pub fn presses_system_key(&self) -> bool {
        self.steps
            .iter()
            .any(|step| matches!(step, Step::SystemKey(_)))
    }

    /// Where the left button is let go last: where a click or the end of a drag lands.
    pub fn click_point(&self) -> Option<Point> {
        self.steps.iter().rev().find_map(|step| match step {
            Step::ButtonUp {
                button: Button::Left,
                at,
                ..
            } => Some(*at),
            _ => None,
        })
    }
}

/// The keys and mouse buttons that are down, in the order they went down.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Held {
    pub keys: Vec<Key>,
    pub buttons: Vec<Button>,
}

/// The modifiers a key is pressed with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Mods {
    pub ctrl: bool,
    /// Option on a Mac.
    pub alt: bool,
    pub shift: bool,
    /// The Windows key; Command on a Mac.
    #[serde(rename = "cmd")]
    pub win: bool,
}

impl Mods {
    pub fn of(held: &Held) -> Self {
        let down = |name: &str| held.keys.iter().any(|key| key.name == name);
        Self {
            ctrl: down("ctrl"),
            alt: down("alt"),
            shift: down("shift"),
            win: down("cmd"),
        }
    }
}

/// What of a plan can need the user's word or land where it must not, whichever system carries it out.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// A mouse button goes down there, or is let go.
    Button {
        at: Point,
        left: bool,
        down: bool,
    },
    /// A key goes down, a modifier's own too.
    Key {
        name: String,
        held: Mods,
    },
    Text(String),
}

impl Plan {
    /// Of one round: every round is the same steps. `held` is what is down before it.
    pub fn acts(&self, held: &Held) -> Vec<Act> {
        let mut down = held.clone();
        let act = |step: &Step| {
            down.note(step);
            Some(match step {
                Step::ButtonDown { button, at, .. } | Step::ButtonUp { button, at, .. } => {
                    Act::Button {
                        at: *at,
                        left: *button == Button::Left,
                        down: matches!(step, Step::ButtonDown { .. }),
                    }
                }
                Step::KeyDown(key) => Act::Key {
                    name: key.name.clone(),
                    held: Mods::of(&down),
                },
                Step::Text(text) => Act::Text(text.clone()),
                Step::Move(_)
                | Step::Drag(..)
                | Step::Scroll { .. }
                | Step::KeyUp(_)
                | Step::SystemKey(_)
                | Step::Wait { .. } => return None,
            })
        };
        self.steps.iter().filter_map(act).collect()
    }
}

impl Held {
    /// For a receipt: the keys by name, then the buttons as `mouse_left`, since `left` is a key.
    pub fn names(&self) -> Vec<String> {
        let buttons = self.buttons.iter().map(|button| {
            match button {
                Button::Left => "mouse_left",
                Button::Right => "mouse_right",
                Button::Middle => "mouse_middle",
            }
            .to_string()
        });
        let keys = self.keys.iter().map(|key| key.name.clone());
        keys.chain(buttons).collect()
    }

    pub fn has(&self, key: &Key) -> bool {
        self.keys.iter().any(|held| held.code == key.code)
    }

    /// Notes what a posted step left down or let go of.
    pub fn note(&mut self, step: &Step) {
        match step {
            // One that is down already was pressed again, as a held key repeats: it is one key.
            Step::KeyDown(key) if !self.has(key) => self.keys.push(key.clone()),
            Step::KeyUp(key) => self.keys.retain(|held| held.code != key.code),
            Step::ButtonDown { button, .. } => self.buttons.push(*button),
            Step::ButtonUp { button, .. } => self.buttons.retain(|held| held != button),
            _ => {}
        }
    }
}

/// A click that borrows the pointer ([`crate::borrow`]).
#[derive(Debug, Clone, PartialEq)]
pub struct BorrowedClick {
    pub target: Point,
    /// The modifiers go down and the pointer moves to the target in one step, the last.
    pub approach: Plan,
    pub press: Plan,
    /// The modifiers come up.
    pub leave: Plan,
}

/// How long the parts of an action take. The pointer moves along a path, not in one jump, so
/// that what it passes sees it pass; a button or a key stays down longer than a frame, so that an
/// app that reads the state once a frame sees it down.
mod pacing {
    pub const MOVE_STEP: f64 = 120.0;
    pub const MOVE_STEPS: u32 = 6;
    pub const MOVE_STEP_MS: u32 = 3;
    /// Between the pointer arriving and a button going down or the wheel turning.
    pub const SETTLE_MS: u32 = 8;
    pub const PRESS_MS: u32 = 20;
    pub const BETWEEN_SYSTEM_KEYS_MS: u32 = 60;
    pub const BETWEEN_CLICKS_MS: u32 = 40;
    /// With a button down the steps are short: apps start a drag after a few of them.
    pub const DRAG_STEP: f64 = 24.0;
    pub const DRAG_STEPS: (u32, u32) = (4, 30);
    pub const DRAG_STEP_MS: u32 = 8;
    pub const DRAG_REST_MS: u32 = 40;
    /// A scroll is one wheel event a line up to this many events, then more lines an event.
    pub const SCROLL_EVENTS: u32 = 10;
    pub const SCROLL_STEP_MS: u32 = 8;
    /// What one text event holds, in UTF-16 units.
    pub const TEXT_UNITS: usize = 20;
    pub const BETWEEN_TEXT_MS: u32 = 8;
}

/// The steps of `action`, whose points are pixels of the frame of `basis`; `pointer` is where the
/// pointer is now and `held` what is down. An error says why it cannot be carried out: nothing
/// is planned in part.
pub fn plan(
    keys: &dyn KeyMap,
    action: &Action,
    basis: &Geometry,
    pointer: Point,
    held: &Held,
) -> Result<Plan, String> {
    let mut route = Route::new(held, pointer);
    let global = |at: &Point| on_screen(at, basis);
    let place = |at: &Option<Point>| at.as_ref().map(global).transpose();
    let chord = |names: &[String]| match names.is_empty() {
        true => Err("no key is named".to_string()),
        false => keys.chord(names),
    };
    match action {
        Action::Click {
            at,
            button,
            count,
            modifiers,
        } => {
            clicks(*count)?;
            let target = place(at)?;
            let pressed = route.press(keys.chord(modifiers)?);
            if let Some(target) = target {
                route.arrive(target);
            }
            route.click(*button, *count);
            route.release(&pressed);
        }
        Action::MouseDown { at, button } => {
            if let Some(target) = place(at)? {
                route.arrive(target);
            }
            route.down(*button, 1);
        }
        Action::MouseUp { at, button } => {
            if let Some(target) = place(at)? {
                route.arrive(target);
            }
            route.up(*button, 1);
        }
        Action::Move { to } => route.travel(global(to)?, None),
        Action::Drag {
            from,
            to,
            button,
            modifiers,
        } => {
            let (start, end) = (place(from)?, global(to)?);
            let pressed = route.press(keys.chord(modifiers)?);
            if let Some(start) = start {
                route.arrive(start);
            }
            route.down(*button, 1);
            // A drag is told from a click by time and distance: the button rests at both ends.
            route.wait(pacing::DRAG_REST_MS);
            route.travel(end, Some(*button));
            route.wait(pacing::DRAG_REST_MS);
            route.up(*button, 1);
            route.release(&pressed);
        }
        Action::Scroll {
            at,
            dx,
            dy,
            modifiers,
        } => {
            let target = place(at)?;
            let (dx, dy) = (whole_lines(*dx)?, whole_lines(*dy)?);
            let pressed = route.press(keys.chord(modifiers)?);
            if let Some(target) = target {
                route.arrive(target);
            }
            route.scroll(dx, dy);
            route.release(&pressed);
        }
        Action::Type { text } => route.steps = typing(keys, text, held)?,
        Action::Key { repeat: 0, .. } => return Err("a key is pressed at least once".into()),
        Action::Key {
            keys: names,
            repeat,
        } => {
            let system = match names.as_slice() {
                [name] => keys.system(name),
                _ => None,
            };
            let between_rounds_ms = match system {
                Some(key) => {
                    route.steps = vec![Step::SystemKey(key?)];
                    pacing::BETWEEN_SYSTEM_KEYS_MS
                }
                None => {
                    let pressed = route.press(chord(names)?);
                    route.wait(pacing::PRESS_MS);
                    route.release(&pressed);
                    pacing::PRESS_MS
                }
            };
            return Ok(Plan {
                steps: route.steps,
                rounds: *repeat,
                between_rounds_ms,
            });
        }
        Action::KeyDown { keys: names } => {
            route.press(chord(names)?);
        }
        Action::KeyUp { keys: names } => {
            let up: Vec<Key> = chord(names)?.into_iter().rev().collect();
            route.release(&up);
        }
        Action::HoldKey {
            keys: names,
            duration_ms,
        } => {
            let pressed = route.press(chord(names)?);
            route.wait(*duration_ms);
            route.release(&pressed);
        }
        Action::Wait { ms } => route.wait(*ms),
        Action::ReleaseAll {} => return Ok(release(held, pointer)),
        // The executor opens it through the system, or has the control scroll into view.
        Action::Open { .. } | Action::Reveal { .. } => {
            return Err("an open or a reveal posts no input".into());
        }
    }
    Ok(route.steps.into())
}

/// The click `action` as a loan of the pointer; `None` for an action that is no click at a point.
pub fn borrowed_click(
    keys: &dyn KeyMap,
    action: &Action,
    basis: &Geometry,
    held: &Held,
) -> Result<Option<BorrowedClick>, String> {
    let Action::Click {
        at: Some(at),
        button,
        count,
        modifiers,
    } = action
    else {
        return Ok(None);
    };
    clicks(*count)?;
    let target = on_screen(at, basis)?;
    let mut route = Route::new(held, target);
    let pressed = route.press(keys.chord(modifiers)?);
    route.steps.push(Step::Move(target));
    let approach = std::mem::take(&mut route.steps).into();
    route.click(*button, *count);
    let press = std::mem::take(&mut route.steps).into();
    route.release(&pressed);
    Ok(Some(BorrowedClick {
        target,
        approach,
        press,
        leave: route.steps.into(),
    }))
}

/// Letting go of everything in `held`: the buttons where the pointer is, then the keys, the last
/// one pressed first.
pub fn release(held: &Held, pointer: Point) -> Plan {
    let mut route = Route::new(held, pointer);
    for button in held.buttons.iter().rev() {
        route.up(*button, 1);
    }
    route.release(&held.keys);
    route.steps.into()
}

fn clicks(count: u8) -> Result<(), String> {
    match count {
        1..=3 => Ok(()),
        _ => Err(format!("a click's count is 1 to 3, not {count}")),
    }
}

fn on_screen(at: &Point, basis: &Geometry) -> Result<Point, String> {
    let [w, h] = basis.image.map(f64::from);
    // The far edge is not part of the image: on the screen it is the first place of whatever
    // lies beside this display.
    match (0.0..w).contains(&at[0]) && (0.0..h).contains(&at[1]) {
        true => Ok(basis.on_screen(*at)),
        false => Err(format!(
            "the point {}, {} is outside the frame's {w} by {h} pixels",
            at[0], at[1]
        )),
    }
}

/// Lines of the wheel: whole ones, and a part of a line is one line.
fn whole_lines(lines: f64) -> Result<i32, String> {
    let whole = lines.round();
    if !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&whole) {
        return Err(format!(
            "{lines} lines is more than the wheel turns in one action"
        ));
    }
    Ok(match whole == 0.0 && lines != 0.0 {
        true => lines.signum() as i32,
        false => whole as i32,
    })
}

/// Text as steps: chunks typed as themselves, and the Enter and Tab keys for line ends and tabs.
/// Where one of those keys is down from an earlier action, it is pressed again and not let go: it
/// types as a held key repeats, and stays held. The first line end waits until the app has taken in the
/// text before it: it may be the end of a name in a dialog. One after it is in a text of many lines.
fn typing(keys: &dyn KeyMap, text: &str, held: &Held) -> Result<Vec<Step>, String> {
    let mut pieces: Vec<Vec<Step>> = Vec::new();
    let mut chunk = String::new();
    let mut taken_in = keys.text_is_taken_in_ms();
    let flush = |chunk: &mut String, pieces: &mut Vec<Vec<Step>>| {
        if chunk.is_empty() {
            return;
        }
        let text = std::mem::take(chunk);
        pieces.push(match keys.one_by_one() {
            true => (text.graphemes(true))
                .map(|character| Step::Text(character.into()))
                .collect(),
            false => vec![Step::Text(text)],
        });
    };
    for character in text.graphemes(true) {
        let name = match character {
            "\t" => Some("tab"),
            ends if ends.starts_with(is_line_end) => Some("enter"),
            _ => None,
        };
        if let Some(name) = name {
            let waits = (name == "enter" && !chunk.is_empty()).then(|| taken_in.take());
            flush(&mut chunk, &mut pieces);
            if let (Some(ms), Some(text)) = (waits.flatten(), pieces.last_mut()) {
                text.push(Step::Wait { ms });
            }
            let key = keys.keys(name)?.swap_remove(0);
            pieces.push(match held.has(&key) {
                true => vec![Step::KeyDown(key)],
                false => vec![
                    Step::KeyDown(key.clone()),
                    Step::Wait {
                        ms: pacing::PRESS_MS,
                    },
                    Step::KeyUp(key),
                ],
            });
            continue;
        }
        let units = character.encode_utf16().count();
        if units > pacing::TEXT_UNITS {
            return Err(format!(
                "the text has one character of {units} UTF-16 units; a key event holds {}",
                pacing::TEXT_UNITS
            ));
        }
        if chunk.encode_utf16().count() + units > pacing::TEXT_UNITS {
            flush(&mut chunk, &mut pieces);
        }
        chunk.push_str(character);
    }
    flush(&mut chunk, &mut pieces);
    let between = [Step::Wait {
        ms: pacing::BETWEEN_TEXT_MS,
    }];
    Ok(pieces.join(&between[..]))
}

/// The steps planned so far, with where they leave the pointer and what they leave down.
struct Route {
    steps: Vec<Step>,
    held: Held,
    pointer: Point,
}

impl Route {
    fn new(held: &Held, pointer: Point) -> Self {
        Self {
            steps: Vec::new(),
            held: held.clone(),
            pointer,
        }
    }

    fn wait(&mut self, ms: u32) {
        self.steps.push(Step::Wait { ms });
    }

    /// Moves the pointer along the straight path to `target`: a drag with the button a drag
    /// action names, or else with one that is down.
    fn travel(&mut self, target: Point, dragging: Option<Button>) {
        let start = self.pointer;
        let far = distance(start, target);
        let button = dragging.or(self.held.buttons.first().copied());
        let (count, pause) = match button {
            None => (
                ((far / pacing::MOVE_STEP).ceil() as u32).clamp(1, pacing::MOVE_STEPS),
                pacing::MOVE_STEP_MS,
            ),
            Some(_) => (
                ((far / pacing::DRAG_STEP).ceil() as u32)
                    .clamp(pacing::DRAG_STEPS.0, pacing::DRAG_STEPS.1),
                pacing::DRAG_STEP_MS,
            ),
        };
        for index in 1..=count {
            if index > 1 {
                self.wait(pause);
            }
            let part = f64::from(index) / f64::from(count);
            let along = |axis: usize| start[axis] + (target[axis] - start[axis]) * part;
            let point = match index == count {
                true => target,
                false => [along(0), along(1)],
            };
            self.steps.push(match button {
                Some(button) => Step::Drag(point, button),
                None => Step::Move(point),
            });
        }
        self.pointer = target;
    }

    /// Moves the pointer to `target` and lets what is under it notice before anything is pressed.
    fn arrive(&mut self, target: Point) {
        self.travel(target, None);
        self.wait(pacing::SETTLE_MS);
    }

    fn click(&mut self, button: Button, count: u8) {
        for click in 1..=count {
            if click > 1 {
                self.wait(pacing::BETWEEN_CLICKS_MS);
            }
            self.down(button, click);
            self.wait(pacing::PRESS_MS);
            self.up(button, click);
        }
    }

    /// Does `step` unless what it presses is down already, or what it lets go of is not.
    fn note(&mut self, step: Step) {
        self.held.note(&step);
        self.steps.push(step);
    }

    fn down(&mut self, button: Button, click: u8) {
        if !self.held.buttons.contains(&button) {
            let at = self.pointer;
            self.note(Step::ButtonDown { button, at, click });
        }
    }

    fn up(&mut self, button: Button, click: u8) {
        if self.held.buttons.contains(&button) {
            let at = self.pointer;
            self.note(Step::ButtonUp { button, at, click });
        }
    }

    /// Presses the keys in order and returns those it pressed: a key that is down already, held
    /// from an earlier action, is not pressed again, and so not let go with the others.
    fn press(&mut self, keys: Vec<Key>) -> Vec<Key> {
        let mut pressed = Vec::new();
        for key in keys {
            if !self.held.has(&key) {
                self.note(Step::KeyDown(key.clone()));
                pressed.push(key);
            }
        }
        pressed
    }

    /// Lets go of those of the keys that are down, the last one first.
    fn release(&mut self, keys: &[Key]) {
        for key in keys.iter().rev() {
            if self.held.has(key) {
                self.note(Step::KeyUp(key.clone()));
            }
        }
    }

    /// Turns the wheel where the pointer is, the lines spread over the events.
    fn scroll(&mut self, dx: i32, dy: i32) {
        let most = dx.unsigned_abs().max(dy.unsigned_abs());
        let count = most.min(pacing::SCROLL_EVENTS) as i32;
        for index in 0..count {
            if index > 0 {
                self.wait(pacing::SCROLL_STEP_MS);
            }
            // Each event takes its share; the first ones take what does not divide evenly.
            let share = |lines: i32| {
                lines / count
                    + match index.unsigned_abs() < (lines % count).unsigned_abs() {
                        true => lines.signum(),
                        false => 0,
                    }
            };
            let at = self.pointer;
            self.steps.push(Step::Scroll {
                at,
                dx: share(dx),
                dy: share(dy),
            });
        }
    }
}
