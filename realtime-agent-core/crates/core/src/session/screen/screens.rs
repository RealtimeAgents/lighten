//! Which display is looked at, when there is more than one: the one the user's window is on when
//! they begin a task, and that one until it ends. It is another one once what the agents do has
//! their app in front on it: whatever they had still to do was decided on a picture of the display
//! before and is not done, and they look there first. The configuration may name the display, and
//! then it stays ([`crate::config::CaptureConfig::fixed`]). With one display nothing of this
//! happens: its shell never says where the front window is ([`ra_protocol::Front`]).

use ra_protocol::{Capture, CaptureTarget, Configure, CoreMessage, Display, Frame, Hotkey, Micros};
use ra_words::say;

use crate::session::request::tell::{Note, Whom};
use crate::session::{Cut, Session};

#[derive(Default)]
pub(in crate::session) struct Screens {
    displays: Vec<Display>,
    /// The display the window in front is on, as the shell said last.
    front: Option<u32>,
    /// The same of the newest frame.
    seen: Option<u32>,
    /// It went from one display to another while an agent, or a client outside the shell, had the
    /// right to act, and is not on the one looked at. The user did not do it: their first touch
    /// would have taken that right.
    moved: bool,
    /// What an agent opened is in front now, by the newest frame.
    opened: bool,
    /// The display that is looked at from now on, until its first picture comes.
    awaited: Option<u32>,
    /// The key with which the user began to speak or type meanwhile.
    key: Option<Hotkey>,
}

impl Screens {
    /// Whether the newest picture is of a display that is looked at no more.
    pub(in crate::session) fn goes_over(&self) -> bool {
        self.awaited.is_some()
    }

    /// Whether the window in front is on the display that is looked at, as of the newest frame.
    pub(super) fn shows_the_front(&self, looked_at: u32) -> bool {
        self.seen.is_none_or(|on| on == looked_at)
    }
}

impl Session {
    /// The displays are these: at the start, and each time they change, as when a laptop's
    /// external one is unplugged. `now_us` is the shell's clock.
    pub(in crate::session) fn on_displays(&mut self, displays: Vec<Display>, now_us: Micros) {
        // For a moment there may be none.
        if self.captured.is_some() && displays.is_empty() {
            return;
        }
        // A task that goes on goes on where it is.
        let stays = displays.iter().find(|display| {
            let it = CaptureTarget::Display { id: display.id };
            self.live() && self.screens.front.is_some() && self.captured == Some(it)
        });
        let main = displays.iter().find(|display| display.main);
        let usual = CaptureTarget::Display {
            id: (stays.or(main).or(displays.first())).map_or(0, |display| display.id),
        };
        let target = self.config.capture.fixed(&displays).unwrap_or(usual);
        self.screens.displays = displays;
        if self.captured.as_ref() == Some(&target) {
            return;
        }
        // Until the first picture of the new display. Said to nobody: it takes a moment.
        if self.captured.is_some() {
            self.capture_stopped(Some(say!("why.displays")), now_us);
        }
        self.screens.awaited = None;
        self.captures(target);
    }

    /// Has the shell capture `target`.
    fn captures(&mut self, target: CaptureTarget) {
        let capture = &self.config.capture;
        let configure = Configure {
            capture: Capture {
                target: target.clone(),
                max_image: capture.max_image,
                max_fps: capture.max_fps,
                heartbeat_ms: capture.heartbeat_ms,
                jpeg_quality: capture.jpeg_quality,
                excluded_apps: capture.excluded_apps.clone(),
            },
            action_gap_ms: self.config.action_gap_ms,
            settle: self.config.settle.into(),
        };
        self.captured = Some(target);
        self.send(CoreMessage::Configure(configure));
    }

    pub(in crate::session) fn on_front(&mut self, display: u32) {
        self.screens.front = Some(display);
    }

    /// Whether `frame` is looked at: not one of the display before that was still on its way.
    pub(in crate::session) fn looks_at_it(&mut self, frame: &Frame) -> bool {
        let display = frame.geometry.display;
        if self
            .screens
            .awaited
            .is_some_and(|awaited| awaited != display)
        {
            return false;
        }
        self.screens.awaited = None;
        let before = std::mem::replace(&mut self.screens.seen, self.screens.front);
        if self.screens.seen == Some(display) {
            self.screens.moved = false;
        } else if before.is_some() && before != self.screens.seen {
            self.screens.moved = self.right.is_an_agent_s();
        }
        true
    }

    /// The user begins something, or speaks to Live: the display their window is on is looked at,
    /// unless a task is under way.
    pub(in crate::session) fn looks_where_the_user_is(&mut self) {
        if let Some(front) = self.screens.front.filter(|_| !self.live()) {
            self.looks_over_to(front);
        }
    }

    /// Whether there is another display than the one looked at, `to`, to go over to; and goes.
    fn looks_over_to(&mut self, to: u32) -> bool {
        let displays = &self.screens.displays;
        let target = CaptureTarget::Display { id: to };
        if self.config.capture.fixed(displays).is_some()
            || self.captured.as_ref() == Some(&target)
            || !displays.iter().any(|display| display.id == to)
        {
            return false;
        }
        self.captures(target);
        self.screens.awaited = Some(to);
        // What changed on the display before is no news of this one.
        self.world.changes = Default::default();
        self.world.recent = Default::default();
        if let Some(guess) = self.speculation.take() {
            self.drop_speculation(guess, None, "another display is looked at");
        }
        true
    }

    /// What an agent opened is in front.
    pub(super) fn opened_there(&mut self) {
        self.screens.opened = true;
    }

    /// No agent has the right to act: what went to another display until now is the user's.
    pub(super) fn others_may_move_it(&mut self) {
        self.screens.moved = false;
    }

    /// What the agents opened, or the window that came to the front by what they did in their app,
    /// is on another display than is looked at: that one is, from now on.
    pub(in crate::session) fn mind_the_display(&mut self) {
        let brought = std::mem::take(&mut self.screens.opened)
            || self.screens.moved && (self.client_acts() || self.works_in_front());
        let Some(to) = self.screens.seen.filter(|_| brought) else {
            return;
        };
        if !self.looks_over_to(to) {
            return;
        }
        self.policy_held(&say!("why.other_display"));
        // What a team gives counts for the screen it says, and the gate refuses it.
        if self.live() && !self.agents[self.actor].config.thinks() {
            self.interrupt(self.actor, Cut::Changed);
        }
        if self.live() {
            self.tell(Whom::Acts, WENT_OVER);
        }
        self.tell(Whom::LooksOn, Note::at_once(WENT_OVER));
    }

    /// What a model is told of the displays, once: that there is more than one.
    pub(in crate::session) fn displays_told(&self) -> Option<String> {
        let count = self.screens.displays.len();
        if count < 2 || self.screens.front.is_none() {
            return None;
        }
        let shown = match self.config.capture.fixed(&self.screens.displays) {
            Some(_) => "the one the user chose",
            None => {
                "the one with the user's window, and another once a window that you open or bring \
                 up is there"
            }
        };
        Some(format!(
            "The computer has {count} displays, and you are shown one of them: {shown}."
        ))
    }

    /// The first picture of the display that is looked at now has come: the user's key is of it.
    pub(in crate::session) fn began_there(&mut self) {
        if let Some(key) = self.screens.key.take() {
            self.began_key(&key);
        }
    }

    /// Whether the moment of the user's `key` waits for that picture.
    pub(in crate::session) fn begins_there(&mut self, key: &Hotkey) -> bool {
        let waits = self.screens.goes_over();
        self.screens.key = waits.then(|| key.clone());
        waits
    }

    /// The words have come that the key was for.
    pub(in crate::session) fn began_elsewhere(&mut self) {
        self.screens.key = None;
    }
}

const WENT_OVER: &str =
    "The window in front is on another display, and from here on you are shown that one.";
