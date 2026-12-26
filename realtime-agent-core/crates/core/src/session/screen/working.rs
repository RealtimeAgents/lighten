//! The app an agent is working in: the one it last opened or acted in, within a task or a Live
//! session. A target that nothing vouches for, a bare point or a name the window in front does
//! not show, is used only there (`crate::locate`): else, when the user has gone back to a terminal and
//! asks for the video to be paused, the click goes to the old place, into the terminal.

use std::time::Duration;

use ra_protocol::{Action, Frame, Frontmost, Micros};
use tokio::time::Instant;

use crate::locate::{self, Away};
use crate::session::Session;

/// How long an app may take to come to the front once it is opened. Until then it is the one the
/// shell says was opened ([`ra_protocol::Way::opened`]) or, where the shell does not say, the
/// first other one that comes once it was carried out: what `open` names and what the app calls
/// itself differ (a path, a web address, a name in another language), so they are not compared.
const OPENS: Duration = Duration::from_secs(10);

#[derive(Clone)]
struct App {
    pid: i64,
    name: String,
}

impl App {
    fn of(front: &Frontmost) -> Self {
        Self {
            pid: front.pid,
            name: front.app.clone(),
        }
    }
}

struct Opening {
    /// The process in front when it was sent, then each other that came until it was carried out,
    /// with when its frame was captured: they may have come by themselves.
    before: Vec<(Micros, i64)>,
    /// When it was carried out, on the shell's clock.
    done_us: Option<Micros>,
    until: Instant,
    /// The app it opened its target in, once the shell said so.
    opened: Option<String>,
}

#[derive(Default)]
pub(in crate::session) struct Working {
    /// `None` until the agent opened or acted in one: then it is the one in front.
    app: Option<App>,
    /// The processes of the apps it has worked in, the latest first: of an app that runs more
    /// than once, as a browser with two profiles does, `open` goes back to the one that was
    /// worked in ([`Action::Open::prefer`]).
    been_in: Vec<i64>,
    /// An `open` whose app has not come to the front.
    opening: Option<Opening>,
    /// What the user said last, and the utterance it is of: the app they name is one to work in
    /// too.
    said: (String, String),
    /// No agent held the right to act for a while since `app` was set: the user may have gone to
    /// another app meanwhile. Their first touch takes the right from an agent that holds it.
    left: bool,
}

impl Working {
    /// One that works in the app `front` names, for a client outside the core.
    pub(in crate::session) fn in_app(front: Option<&Frontmost>) -> Self {
        Self {
            app: front.map(App::of),
            ..Self::default()
        }
    }

    /// Another app is in front than the one the agent is working in, or than one the user named.
    pub(in crate::session) fn away(&self, front: Option<&Frontmost>) -> Option<Away> {
        let (own, front) = (self.app.as_ref()?, front?);
        (own.pid != front.pid && !locate::mentions(&self.said.1, &front.app)).then(|| Away {
            front: front.app.clone(),
            own: own.name.clone(),
            asks: true,
        })
    }

    /// What the user said last.
    pub(in crate::session) fn words(&self) -> &str {
        &self.said.1
    }

    /// The user said `text`: a piece of the utterance `id`, or all of it.
    pub(in crate::session) fn said(&mut self, id: &str, text: &str) {
        if self.said.0 != id {
            self.said = (id.to_string(), String::new());
        }
        self.said.1.push_str(text);
    }

    /// The agent sends an action, with `front` in front; `aimed` when its target was found. Keys
    /// go wherever the user left them, and say nothing of where the agent works.
    fn sent(&mut self, action: &Action, aimed: bool, front: Option<&Frontmost>) {
        if let Action::Open { .. } = action {
            self.opening = Some(Opening {
                before: front.map(|front| (0, front.pid)).into_iter().collect(),
                done_us: None,
                until: Instant::now() + OPENS,
                opened: None,
            });
        } else if (aimed || self.app.is_none())
            && let Some(front) = front
        {
            self.is_in(front);
        }
    }

    fn is_in(&mut self, front: &Frontmost) {
        self.been_in.retain(|pid| *pid != front.pid);
        self.been_in.insert(0, front.pid);
        self.app = Some(App::of(front));
        self.left = false;
    }

    /// The frame captured at `at_us`, the newest, shows `front` in front. Whether it is what an
    /// `open` before it brought there.
    fn shown(&mut self, front: &Frontmost, at_us: Micros) -> bool {
        let its = |opening: &mut Opening| match (&opening.opened, opening.done_us) {
            (Some(_), _) => front.bundle_id == opening.opened,
            (None, done_us) => {
                let new = opening.before.iter().all(|(_, pid)| *pid != front.pid);
                let its = new && done_us.is_some_and(|done_us| done_us < at_us);
                if new && !its {
                    opening.before.push((at_us, front.pid));
                }
                its
            }
        };
        if let Some(opening) = self.opening.take_if(its)
            && Instant::now() <= opening.until
        {
            self.is_in(front);
            return true;
        }
        false
    }
}

impl Session {
    /// A task began with the user's `text`. Within a Live session the agents go on in the app
    /// Live works in.
    pub(in crate::session) fn works_anew(&mut self, text: &str) {
        if !self.live_mode.follows() {
            self.working = Working::default();
        }
        self.works_said(text);
    }

    /// The user typed `text`.
    pub(in crate::session) fn works_said(&mut self, text: &str) {
        self.working.said = (String::new(), text.to_string());
    }

    /// An agent's action goes to the gate. Returns the process in front, for
    /// [`Session::worked`].
    pub(in crate::session) fn works(&mut self, action: &Action, aimed: bool) -> Option<i64> {
        if matches!(action, Action::Wait { .. } | Action::ReleaseAll {}) {
            return None;
        }
        let front = self.world.frame.as_ref()?.meta.frontmost.as_ref();
        self.working.sent(action, aimed, front);
        front.map(|front| front.pid)
    }

    /// The screen is at rest after an agent's action, an `open` when `opens`, sent with the
    /// process `before` in front. The app the action brought to the front is the one the agent
    /// works in now, and so is the one in front after an `open` that brought none, when it was
    /// there already.
    pub(in crate::session) fn worked(&mut self, opens: bool, before: Option<i64>) {
        let front = self.world.frame.as_ref();
        let Some(front) = front.and_then(|frame| frame.meta.frontmost.as_ref()) else {
            return;
        };
        let brought = before.is_some_and(|before| before != front.pid);
        // The app of an `open` is still to come: what came meanwhile is not the one.
        let opening = self.working.opening.as_ref();
        let there = opening.is_some_and(|opening| {
            opening.opened.is_none()
                && (opening.before.first()).is_none_or(|(_, pid)| *pid == front.pid)
        });
        if self.right_is_ours() && (brought && !(opens && opening.is_some()) || there) {
            self.working.is_in(front);
            if there {
                self.opened_there();
            }
        }
    }

    /// The app in front is the one the agents work in, and no agent has let go of the right to act
    /// since they were last at work in it.
    pub(super) fn works_in_front(&self) -> bool {
        let front = (self.world.frame.as_ref()).and_then(|frame| frame.meta.frontmost.as_ref());
        let own = self.working.app.as_ref().filter(|_| !self.working.left);
        front
            .zip(own)
            .is_some_and(|(front, own)| front.pid == own.pid)
    }

    /// No agent holds the right to act any more.
    pub(in crate::session) fn works_left(&mut self) {
        self.working.left = true;
        self.others_may_move_it();
    }

    /// The app in front and the one the agents work in, when they are not one.
    pub(in crate::session) fn away(&self) -> Option<Away> {
        let frame = self.world.frame.as_ref()?;
        let away = self.working.away(frame.meta.frontmost.as_ref())?;
        // Where nobody touched the computer since it acted there is nothing to ask: its own command
        // brought the app, late, or a program came up by itself. A workbook that `cmd+o` opens in
        // Finder can come 0.3 s after the screen was at rest. Nor is there where the task goes on
        // alone, or nobody answers.
        let asks = self.working.left && !self.rules().goes_on_alone && self.config.has("ask");
        Some(Away { asks, ..away })
    }

    /// The processes the agents have worked in, the latest first.
    pub(in crate::session) fn works_in(&self) -> Vec<i64> {
        self.working.been_in.clone()
    }

    /// An `open` is over. It was carried out at `done_us`, in the app `opened` when the shell can
    /// tell, which may be in front already; with no `done_us` it was not, and no app is to come.
    pub(in crate::session) fn works_opened(
        &mut self,
        done_us: Option<Micros>,
        opened: Option<&str>,
    ) {
        let Some(at_us) = done_us else {
            self.working.opening = None;
            return;
        };
        let sent = self.working.opening.take();
        let mut before = sent.map_or(Vec::new(), |opening| opening.before);
        // A frame of after it may have come before the word that it is over.
        before.retain(|(shown_us, _)| *shown_us <= at_us);
        self.working.opening = Some(Opening {
            before,
            done_us,
            until: Instant::now() + OPENS,
            opened: opened.map(str::to_string),
        });
        let frame = self.world.frame.as_ref().map(|frame| &frame.meta);
        if let Some(frame) = frame
            && let Some(front) = &frame.frontmost
            && self.working.shown(front, frame.captured_us)
        {
            self.opened_there();
        }
    }

    pub(in crate::session) fn works_shown(&mut self, frame: &Frame) {
        if let Some(front) = &frame.frontmost
            && self.working.shown(front, frame.captured_us)
        {
            self.opened_there();
        }
    }
}
