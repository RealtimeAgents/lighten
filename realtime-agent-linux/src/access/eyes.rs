//! What is under an action, asked just before it is done.

use std::time::Duration;

use atspi::State;
use ra_protocol::{Point, Rect};
use ra_shell::landing::WindowAt;
use ra_shell::reading::Beside;
use ra_shell::risk::{Control, Under};

use super::walk::Bounds;
use super::{Access, Facts, hands, role};
use crate::x11::desktop::{self, Seen};

/// Asks on a thread of its own, so that a program that hangs holds an action up no longer than
/// this.
pub struct Eyes(Beside<Option<Access>>);

const WAIT: Duration = Duration::from_millis(500);
/// The bus itself is given a little less.
const ASKS: Duration = Duration::from_millis(400);

impl Eyes {
    pub fn new() -> Self {
        Self(Beside::start(|| Box::new(Access::new())))
    }
}

impl Default for Eyes {
    fn default() -> Self {
        Self::new()
    }
}

fn control(window: &Seen, facts: Option<&Facts>) -> Control {
    Control {
        app: window.app_name().unwrap_or_default().into(),
        app_id: window.app_id(),
        role: facts.and_then(role),
        name: facts.and_then(Facts::called).unwrap_or_default(),
        // Whether it is a menu or none of the known kinds, and what an empty field shows, is not read here.
        ..Control::default()
    }
}

impl Access {
    /// What has the keyboard in a window. The bus has no question for it: the objects are gone
    /// through for the one that says so, and that one is asked first the next time.
    pub(super) fn has_keyboard(&self, window: &Seen) -> Option<(atspi::ObjectRefOwned, Facts)> {
        let everywhere = Rect {
            x: f64::MIN / 4.0,
            y: f64::MIN / 4.0,
            w: f64::MAX / 2.0,
            h: f64::MAX / 2.0,
        };
        let bounds = Bounds {
            visible: everywhere,
            out_of_sight: false,
            nodes: 4000,
            end: std::time::Instant::now() + ASKS,
            goes_on: &|| true,
        };
        let found = self.within(WAIT, async {
            let known = self.focused.borrow().clone();
            let known = known.filter(|(of, _)| *of == window.window.0);
            let (root, shift) = self.window(window).await?;
            if let Some((_, one)) = known
                && self.states(&one).await.contains(State::Focused)
            {
                return Some((one.clone(), self.facts(&one, shift).await));
            }
            let walked = self.walk(vec![(root, shift)], &bounds).await;
            // A window says it of itself too, and a list of itself and of its item.
            let mut order = walked.in_order().into_iter().rev();
            let place = order.find(|at| walked.all[*at].facts.has(State::Focused))?;
            let found = &walked.all[place];
            Some((found.one.clone(), found.facts.clone()))
        });
        let found = found.flatten();
        let kept = found
            .as_ref()
            .map(|(one, _)| (window.window.0, one.clone()));
        *self.focused.borrow_mut() = kept;
        found
    }
}

impl Under for Eyes {
    fn control(&self, at: Point) -> Option<Control> {
        let window = desktop::at(at)?;
        let seen = window.clone();
        let found = self.0.ask(WAIT, move |access| {
            let walked = access.as_ref()?.at(&seen, at, ASKS / 2);
            let mut all = walked.outward().map(|found| &found.facts);
            let first = all.next()?;
            let named = match role(first) {
                Some(_) => first,
                None => all.find(|facts| role(facts).is_some()).unwrap_or(first),
            };
            Some(named.clone())
        });
        let facts = found.flatten();
        let mut control = control(&window, facts.as_ref());
        control.closes_window = window.closes(at);
        Some(control)
    }

    fn focus(&self) -> Option<Control> {
        let window = desktop::front()?;
        let seen = window.clone();
        let found = self.0.ask(WAIT, move |access| {
            let (_, facts) = access.as_ref()?.has_keyboard(&seen)?;
            Some(facts)
        });
        Some(control(&window, found.flatten().as_ref()))
    }

    fn written(&self) -> Option<String> {
        let window = desktop::front()?;
        let found = self.0.ask(WAIT, move |access| {
            let access = access.as_ref()?;
            let (one, _) = access.has_keyboard(&window)?;
            access.within(ASKS, hands::text(access, &one)).flatten()
        });
        found.flatten()
    }

    fn title(&self, at: Option<Point>) -> Option<String> {
        match at {
            Some(at) => desktop::at(at),
            None => desktop::front(),
        }?
        .window
        .title()
    }

    fn windows(&self, at: Point) -> Vec<WindowAt> {
        desktop::landings(at)
    }

    fn window(&self, at: Point) -> Option<u32> {
        desktop::at(at).map(|one| one.window.0)
    }

    fn front(&self) -> Option<(i64, Option<u32>)> {
        let front = desktop::front()?;
        Some((front.pid, Some(front.window.0)))
    }
}
