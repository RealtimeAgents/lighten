//! Actions done on the control itself, through the system's accessibility, without input events:
//! the real pointer stays the user's. A click that lands on a control of the front window's table
//! is a press, or for an empty text field a focus. Each is read back, and one that showed no effect
//! says so; one the app refused before doing anything goes the ordinary way instead, one that got no
//! answer does not: it may have happened. Text is typed with the keyboard, which needs no pointer:
//! a page misses what is put into its field in another way.

use std::time::{Duration, Instant};

use ra_protocol::{Action, Button, Element, ElementRole, Point, Rect};
use serde::Deserialize;

use crate::elements::{Table, role_in_words};
use crate::plan::KeyMap;

/// What a control holds, as far as it is read back.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Value {
    On(bool),
    /// Neither on nor off.
    Mixed,
    Text(String),
}

/// What became of a request to an app.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Call {
    Done,
    /// The app did nothing, and why.
    Refused(String),
    NoAnswer,
}

/// Why a control was not found.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Miss {
    NoAnswer,
    Other(String),
}

/// The system's accessibility, for one control at a time.
pub trait Controls {
    /// One live control.
    type One: Clone;
    /// The control at `point` of the app `pid` that `listed` is, where it was listed.
    fn find(&self, listed: &Element, pid: i64, point: Point) -> Result<Self::One, Miss>;
    fn value(&self, control: &Self::One) -> Option<Value>;
    /// Presses, switches or chooses it: what a click on it does.
    fn press(&self, control: &Self::One) -> Call;
    fn focus(&self, control: &Self::One) -> Call;
    fn has_keyboard(&self, control: &Self::One) -> bool;
    /// The control of this role and name that is out of sight in the window.
    fn out_of_sight(
        &self,
        role: ElementRole,
        name: &str,
        place: Point,
        table: &Table,
        visible: &Rect,
    ) -> Result<Self::One, Miss>;
    fn in_sight(&self, control: &Self::One, visible: &Rect) -> bool;
    fn scroll_into_view(&self, control: &Self::One) -> Call;
    /// Finds what scrolls the control a page nearer, for where its app cannot scroll to it at once, and
    /// gives the request that does; `None` where there is nothing more to scroll.
    fn a_page_nearer(&self, _: &Self::One) -> Option<Box<dyn Fn() -> Call + '_>> {
        None
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Choice {
    Press(Element),
    Focus(Element),
    /// As input events, and why.
    Events(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Ended {
    Done,
    NoEffect(String),
    NoAnswer(String),
    /// Nothing was done: it goes as input events.
    Refused(String),
    Stopped,
}

/// Makes a request of an app's, or `None` when the action was told to stop.
pub type Act<'a> = &'a dyn Fn(&dyn Fn() -> Call) -> Option<Call>;

pub(crate) const READ_BACK: Duration = Duration::from_millis(200);
const READ_BACK_STEP: Duration = Duration::from_millis(20);
/// How long a control that is told to scroll into view may take to come: a page may scroll there
/// slowly, for the eye.
const REVEAL: Duration = Duration::from_millis(500);
/// How long after one page the next follows, and how long that goes on: a list that loads more as it
/// scrolls has no end.
const PAGE: Duration = Duration::from_millis(100);
const PAGING: Duration = Duration::from_secs(2);

/// How to do `action`, whose click lands at `at`, without input events.
pub fn choose(
    action: &Action,
    at: Option<Point>,
    table: Option<&Table>,
    keys: &dyn KeyMap,
) -> Choice {
    use ElementRole::{
        Button as PushButton, Checkbox, ComboBox, DisclosureTriangle, Link, MenuItem,
        PasswordField, RadioButton, SearchField, Switch, Tab, TextArea, TextField,
    };
    let events = |why: &str| Choice::Events(why.into());
    match action {
        Action::Click {
            button: Button::Left,
            count: 1,
            modifiers,
            ..
        } if modifiers.is_empty() => {
            let Some(at) = at else {
                return events("a click where the pointer is needs the pointer");
            };
            let Some(table) = table else {
                return events("no controls were read for the window in front");
            };
            let Some(control) = table.at(at) else {
                return events("no control of the controls table is at the point");
            };
            let named = named(control);
            if !control.enabled {
                return Choice::Events(format!("{named} at the point is disabled"));
            }
            match control.role {
                PushButton | Link | Checkbox | Switch | RadioButton | Tab | MenuItem
                | DisclosureTriangle => Choice::Press(control.clone()),
                TextField | SearchField | TextArea | ComboBox | PasswordField => {
                    Choice::Focus(control.clone())
                }
                _ => Choice::Events(format!("{named} at the point is clicked with the pointer")),
            }
        }
        Action::Click { modifiers, .. } if !modifiers.is_empty() => {
            events("a click with keys held needs the pointer")
        }
        Action::Click { count: 2.., .. } => events("a double or triple click needs the pointer"),
        Action::Click { .. } => events("a right or middle click needs the pointer"),
        Action::Type { .. } => events("text is typed with the keyboard"),
        Action::Drag { .. } => events("a drag needs the pointer"),
        Action::Scroll { .. } => events("a scroll needs the pointer"),
        Action::Move { .. } | Action::MouseDown { .. } | Action::MouseUp { .. } => {
            events("it moves or presses the pointer itself")
        }
        Action::Key { keys: names, .. } if names.iter().any(|name| keys.system(name).is_some()) => {
            events("the computer itself takes this key, whatever app is in front")
        }
        Action::Key { .. }
        | Action::KeyDown { .. }
        | Action::KeyUp { .. }
        | Action::HoldKey { .. } => events("keys are pressed with the keyboard"),
        Action::ReleaseAll {} => events("what is down is let go as events"),
        Action::Wait { .. } | Action::Open { .. } | Action::Reveal { .. } => {
            events("it posts no input")
        }
    }
}

pub fn named(control: &Element) -> String {
    let role = role_in_words(control.role);
    match &control.name {
        Some(name) => format!("the {role} \"{name}\""),
        None => format!("the {role} with no name"),
    }
}

pub fn press<C: Controls>(controls: &C, one: &C::One, listed: &Element, act: Act) -> Ended {
    use ElementRole::{Checkbox, DisclosureTriangle, RadioButton, Switch, Tab};
    let named = named(listed);
    let before = controls.value(one);
    match act(&|| controls.press(one)) {
        None => return Ended::Stopped,
        Some(Call::Refused(why)) => {
            return Ended::Refused(format!(
                "the press on {named} through Accessibility was refused ({why})"
            ));
        }
        Some(Call::NoAnswer) => {
            return Ended::NoAnswer(format!(
                "{named} did not answer the press through Accessibility in time; it may still have \
                 been pressed"
            ));
        }
        Some(Call::Done) => {}
    }
    let took = |now: Option<Value>| match listed.role {
        Checkbox | Switch | DisclosureTriangle => now.is_some() && now != before,
        _ => now == Some(Value::On(true)),
    };
    let shows = match listed.role {
        Checkbox | Switch | DisclosureTriangle => before.is_some(),
        RadioButton | Tab => true,
        _ => false,
    };
    if !shows || read_back(READ_BACK, || took(controls.value(one))) {
        return Ended::Done;
    }
    let reads = match controls.value(one) {
        Some(Value::On(true)) => "on",
        Some(Value::On(false)) => "off",
        Some(Value::Mixed) => "mixed",
        Some(Value::Text(_)) => "the same text",
        None => "nothing",
    };
    Ended::NoEffect(format!(
        "{named} still reads {reads} {} ms after the press through Accessibility",
        READ_BACK.as_millis()
    ))
}

pub fn focus<C: Controls>(controls: &C, one: &C::One, listed: &Element, act: Act) -> Ended {
    let named = named(listed);
    if matches!(controls.value(one), Some(Value::Text(text)) if !text.is_empty()) {
        return Ended::Refused(format!(
            "{named} holds text, and a click puts the caret where it lands"
        ));
    }
    match act(&|| controls.focus(one)) {
        None => return Ended::Stopped,
        Some(Call::Refused(why)) => {
            return Ended::Refused(format!(
                "giving {named} the keyboard through Accessibility was refused ({why})"
            ));
        }
        Some(Call::NoAnswer) => {
            return Ended::NoAnswer(format!(
                "{named} did not answer through Accessibility in time; it may have the keyboard \
                 all the same"
            ));
        }
        Some(Call::Done) => {}
    }
    match read_back(READ_BACK, || controls.has_keyboard(one)) {
        true => Ended::Done,
        false => Ended::NoEffect(format!(
            "{named} did not take the keyboard when given it through Accessibility"
        )),
    }
}

/// Scrolls the control of the window of `table` that is out of sight into view.
pub fn reveal<C: Controls>(
    controls: &C,
    role: ElementRole,
    name: &str,
    place: Point,
    table: &Table,
    visible: &Rect,
    act: Act,
) -> Ended {
    let one = match controls.out_of_sight(role, name, place, table, visible) {
        Ok(one) => one,
        Err(Miss::NoAnswer) => {
            return Ended::Refused("the app did not answer through Accessibility in time".into());
        }
        Err(Miss::Other(why)) => return Ended::Refused(why),
    };
    let what = format!("the {} \"{name}\"", role_in_words(role));
    // How it ended with this request, or `None` where the next may bring it.
    let ended = |asked: Option<Call>, within: Duration| match asked {
        None => Some(Ended::Stopped),
        Some(Call::NoAnswer) => Some(Ended::NoAnswer(format!(
            "the app did not answer in time when {what} was to scroll into view through \
             Accessibility; it may have"
        ))),
        Some(Call::Refused(why)) => Some(Ended::Refused(format!(
            "{what} cannot be scrolled into view through Accessibility ({why})"
        ))),
        Some(Call::Done) => {
            read_back(within, || controls.in_sight(&one, visible)).then_some(Ended::Done)
        }
    };
    let at_once = ended(act(&|| controls.scroll_into_view(&one)), REVEAL);
    if !matches!(at_once, None | Some(Ended::Refused(_))) {
        return at_once.expect("it ended");
    }
    let until = Instant::now() + PAGING;
    let mut pages = false;
    while Instant::now() < until
        && let Some(page) = controls.a_page_nearer(&one)
    {
        pages = true;
        if let Some(ended) = ended(act(&*page), PAGE) {
            return ended;
        }
    }
    at_once.filter(|_| !pages).unwrap_or_else(|| {
        Ended::NoEffect(format!(
            "{what} is not in sight after it was to scroll into view through Accessibility"
        ))
    })
}

pub(crate) fn read_back(within: Duration, mut holds: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + within;
    loop {
        if holds() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(READ_BACK_STEP);
    }
}
