//! Which pieces of a typed text went into a password field: the core keeps those out of its files
//! ([`ra_protocol::Way::passwords`]). What has the keyboard is read after each piece, and only
//! while there may be a password field: the front window lists one, or the user was asked about
//! the text.

use std::time::{Duration, Instant};

use ra_protocol::{ElementRole, Micros};

use crate::elements::Table;
use crate::plan::{Plan, Step};
use crate::poster::{Ending, Posted};
use crate::risk::{Control, Under};

/// How long an app may take to say that the keyboard went to another control.
pub const MOVES_WITHIN: Duration = Duration::from_millis(200);
pub const LOOK_EVERY: Duration = Duration::from_millis(10);

/// Whether the front window lists a password field.
pub fn listed(table: Option<&Table>) -> bool {
    table.is_some_and(|table| {
        let password = |item: &ra_protocol::Element| item.role == ElementRole::PasswordField;
        !table.secure.is_empty() || table.items.iter().any(password)
    })
}

/// Something done here that may have taken the keyboard to another control: a click, a Tab, a
/// Return. An app says somewhat later that it did.
#[derive(Debug, Clone)]
pub struct Moved {
    pub at: Micros,
    /// What had the keyboard before.
    pub from: Option<Control>,
    /// The control that was clicked, as the window lists it.
    pub onto: Option<ra_protocol::Element>,
}

impl Moved {
    fn shows(&self, focus: &Control) -> bool {
        let clicked = |onto: &ra_protocol::Element| {
            focus.role == Some(onto.role) && Some(&focus.name) == onto.name.as_ref()
        };
        self.from.as_ref() != Some(focus) || self.onto.as_ref().is_some_and(clicked)
    }
}

/// Types the text of `plan` with `post`, and returns with its report the pieces that went into a
/// password field, or may have: all that were not seen to go elsewhere. `moved` is what may have
/// moved the keyboard just before, and says afterwards whether the text did; `into`: a password
/// field was clicked just before.
pub fn typed(
    plan: &Plan,
    under: &dyn Under,
    moved: &mut Option<Moved>,
    mut into: bool,
    mut post: impl FnMut(&Plan) -> Posted,
) -> (Posted, Vec<[u32; 2]>) {
    let mut report = Posted {
        ending: Ending::Finished,
        first_us: None,
        last_us: None,
        done: 0,
        of: plan.count(),
    };
    let mut passwords = Vec::new();
    // The keys that did not move the keyboard from where it is, as a Return in a letter.
    let mut stay: Vec<&str> = Vec::new();
    let mut at = 0;
    let parts = parts(plan);
    for part in &parts {
        let key = part.steps.iter().find_map(|step| match step {
            Step::KeyDown(key) => Some(key.name.as_str()),
            _ => None,
        });
        if key.is_some() && report.ending == Ending::Finished {
            *moved = Some(Moved {
                at: 0,
                from: under.focus(),
                onto: None,
            });
        }
        if report.ending == Ending::Finished {
            let next = post(part);
            report.ending = next.ending;
            report.first_us = report.first_us.or(next.first_us);
            report.last_us = next.last_us.or(report.last_us);
            report.done += next.done;
            if let Some(moved) = moved.as_mut().filter(|_| key.is_some()) {
                moved.at = report.last_us.unwrap_or_default();
            }
        }
        let keys = part
            .steps
            .iter()
            .filter(|step| matches!(step, Step::KeyDown(_)));
        let from = at + keys.count() as u32;
        at += part.characters(part.count()) as u32;
        if from == at {
            continue;
        }
        let into = std::mem::take(&mut into);
        let elsewhere = report.ending == Ending::Finished
            && went_elsewhere(under, moved.take().as_ref(), into, key, &mut stay);
        if !elsewhere {
            passwords.push([from, at]);
        }
    }
    (report, passwords)
}

/// Whether what has the keyboard after a piece is seen to be no password field.
fn went_elsewhere<'a>(
    under: &dyn Under,
    moved: Option<&Moved>,
    into: bool,
    key: Option<&'a str>,
    stay: &mut Vec<&'a str>,
) -> bool {
    let until = Instant::now() + MOVES_WITHIN;
    loop {
        // Where the app does not say, it may be one.
        let Some(focus) = under.focus().filter(|focus| focus.role.is_some()) else {
            return false;
        };
        if focus.role == Some(ElementRole::PasswordField) {
            return false;
        }
        let over = Instant::now() >= until;
        if into {
            // It was clicked, and the app does not say so yet.
            if over {
                return false;
            }
        } else if moved.is_none_or(|moved| moved.shows(&focus))
            || key.is_some_and(|key| stay.contains(&key))
        {
            return true;
        } else if over {
            stay.extend(key);
            return true;
        }
        std::thread::sleep(LOOK_EVERY);
    }
}

/// The plan of a text, cut before each key that comes after a piece of it.
fn parts(plan: &Plan) -> Vec<Plan> {
    let mut parts = vec![Vec::new()];
    for step in &plan.steps {
        let part = parts.last_mut().expect("one at least");
        let text = |step: &Step| matches!(step, Step::Text(_));
        if matches!(step, Step::KeyDown(_)) && part.iter().any(text) {
            parts.push(vec![step.clone()]);
        } else {
            part.push(step.clone());
        }
    }
    parts.into_iter().map(Plan::from).collect()
}
