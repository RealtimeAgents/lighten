//! What is under an action, asked just before it is done.

use std::time::Duration;

use ra_protocol::Point;
use ra_shell::landing::WindowAt;
use ra_shell::reading::Beside;
use ra_shell::risk::{Control, Under};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    HTCLOSE, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_NCHITTEST,
};

use super::{Access, Facts, hands, role};
use crate::desktop::{self, Window};

/// Asks on a thread of its own, so that a program that hangs holds an action up no longer than
/// this.
pub struct Eyes(Beside<Option<Access>>);

const WAIT: Duration = Duration::from_millis(500);

impl Eyes {
    pub fn new() -> Self {
        Self(Beside::start(|| Box::new(Access::new().ok())))
    }
}

impl Default for Eyes {
    fn default() -> Self {
        Self::new()
    }
}

fn control(pid: i64, facts: Option<&Facts>) -> Control {
    Control {
        app: desktop::app_name(pid).unwrap_or_default().into(),
        app_id: desktop::app_id(pid),
        role: facts.and_then(role),
        name: facts.and_then(Facts::called).unwrap_or_default(),
        // Whether it is a menu or none of the known kinds, and what an empty field shows, is not read here.
        ..Control::default()
    }
}

/// Whether a window says that the place is its own close button, wherever it draws that.
fn closes(window: Window, at: Point) -> bool {
    let [x, y] = at.map(|side| side.floor() as i32 as i16 as u16 as u32);
    let mut said = 0;
    // SAFETY: the message asks a question and changes nothing, and the wait has an end.
    let answered = unsafe {
        SendMessageTimeoutW(
            window.handle(),
            WM_NCHITTEST,
            WPARAM(0),
            LPARAM((y << 16 | x) as i32 as isize),
            SMTO_ABORTIFHUNG,
            100,
            Some(&mut said),
        )
    };
    answered.0 != 0 && said == HTCLOSE as usize
}

impl Under for Eyes {
    fn control(&self, at: Point) -> Option<Control> {
        let window = Window::at(at).next()?;
        let found = self.0.ask(WAIT, move |access| {
            let mut all = access.as_ref()?.at(at).map(|(_, facts)| facts);
            let first = all.next()?;
            let first = match role(&first) {
                Some(_) => first,
                None => all.find(|facts| role(facts).is_some()).unwrap_or(first),
            };
            Some(first)
        });
        let facts = found.flatten();
        let mut control = control(window.pid(), facts.as_ref());
        control.closes_window = closes(window, at);
        Some(control)
    }

    fn focus(&self) -> Option<Control> {
        let pid = Window::front()?.pid();
        let found = self.0.ask(WAIT, |access| {
            let (_, facts) = access.as_ref()?.focused()?;
            Some(facts)
        });
        Some(control(pid, found.flatten().as_ref()))
    }

    fn default_button(&self) -> Option<Control> {
        let window = Window::front()?;
        let button = window.default_button()?;
        let found = self
            .0
            .ask(WAIT, move |access| access.as_ref()?.of(button.handle()));
        Some(control(window.pid(), Some(&found.flatten()?)))
    }

    fn written(&self) -> Option<String> {
        let found = self.0.ask(WAIT, |access| {
            let (one, _) = access.as_ref()?.focused()?;
            hands::text(&one)
        });
        found.flatten()
    }

    fn title(&self, at: Option<Point>) -> Option<String> {
        match at {
            Some(at) => Window::at(at).next(),
            None => Window::front(),
        }?
        .title()
    }

    fn windows(&self, at: Point) -> Vec<WindowAt> {
        desktop::landings(at)
    }

    fn window(&self, at: Point) -> Option<u32> {
        Window::at(at).next().map(|window| window.0)
    }

    fn front(&self) -> Option<(i64, Option<u32>)> {
        let front = Window::front()?;
        Some((front.pid(), Some(front.0)))
    }
}
