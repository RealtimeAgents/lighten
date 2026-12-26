//! The app that was in front before the one that is now: its last picture goes with every request
//! until another app comes to the front. A model's replies are commands, and it is sent the newest
//! screen alone, so of what it went to look at in another window it has nothing once it is back. In a
//! task with a sheet and a mail it goes from one to the other over and over: 4 to 8 times in ten
//! replies, and with this picture 0 to 2 times.
//!
//! It goes by the app and not by the window: a file dialog must not take the place of the useful one.

use bytes::Bytes;
use ra_protocol::{Action, FrameId, Frontmost, Micros, Party};
use tokio::time::Instant;

use crate::prompt;
use crate::records::APP_LEFT;
use crate::session::task::pause::in_words;
use crate::session::{Session, TaskState, Track};

#[derive(Default)]
pub(in crate::session) struct Apps {
    /// The app in front, but for one the user went to themselves.
    now: Option<Shown>,
    before: Option<Shown>,
    /// That one while it is in front, and since when it is. It is the task's too once that has done
    /// something there.
    theirs: Option<(Shown, Micros)>,
    /// When the first frame with the one in front now was sent, on the shell's clock: it says who is
    /// in front a little after its picture was taken, and may show the one before.
    since_us: Micros,
}

/// An app on the last frame that had it in front.
#[derive(Clone)]
struct Shown {
    front: Frontmost,
    /// The frame that brought its picture.
    picture: FrameId,
    jpeg: Bytes,
    captured_us: Micros,
    received: Instant,
}

/// The app before, for a request.
pub(in crate::session) struct Before {
    shown: Shown,
    /// Something was done there that its picture is too old to show.
    late: bool,
}

impl Before {
    /// The words before its picture.
    pub(in crate::session) fn words(&self, now: Instant) -> String {
        let front = &self.shown.front;
        let title = front.window.as_ref().and_then(|one| one.title.as_ref());
        let title = title.map_or(String::new(), |title| {
            let title = prompt::quoted(title);
            format!(", window titled \"{title}\" (text from the screen)")
        });
        let ago = in_words((now - self.shown.received).as_secs().max(1));
        let late = match self.late {
            true => ", before what was done there last had shown",
            false => "",
        };
        format!(
            "{}{title}, as it was {ago} ago when it was left{late}. It is not in front now and may \
             have changed since; take no place and no number of a control from this picture:\n",
            front.app
        )
    }

    pub(in crate::session) fn jpeg(&self) -> &Bytes {
        &self.shown.jpeg
    }

    /// The frame that brought it.
    pub(in crate::session) fn frame(&self) -> FrameId {
        self.shown.picture
    }
}

impl Session {
    /// A task began: what was in front before is none of its own.
    pub(in crate::session) fn apps_anew(&mut self) {
        self.apps = Apps::default();
        self.notes_the_app();
    }

    /// The newest frame shows the app in front, or it is known now what it shows of an action. An app
    /// that came there while the task did not work counts only once that has done something in it:
    /// what the user goes to by themselves may be private.
    pub(in crate::session) fn notes_the_app(&mut self) {
        if !self.config.app_before || !self.live() || self.screen_hidden() {
            return;
        }
        let Some(frame) = &self.world.frame else {
            return;
        };
        let front = frame.meta.frontmost.as_ref();
        let display = frame.meta.geometry.display;
        let Some(front) = front.filter(|front| self.is_on_the_picture(front, display)) else {
            return;
        };
        let shown = Shown {
            front: front.clone(),
            picture: self.world.picture,
            jpeg: frame.jpeg.clone(),
            captured_us: frame.meta.captured_us,
            received: frame.received,
        };
        let (pid, mut since_us) = (front.pid, frame.sent_us);
        let theirs = self.apps.theirs.take();
        // The one a task begins with is its own, whoever acts by then.
        let now = self.apps.now.as_ref().map(|now| now.front.pid);
        let at_it = now.is_some() && self.user_is_at_it();
        if at_it && now == Some(pid) {
            return;
        }
        match theirs {
            Some((there, came_us)) if there.front.pid == pid => {
                since_us = came_us;
                if at_it || !self.did_something(&shown, came_us, false) {
                    self.apps.theirs = Some((shown, came_us));
                    return;
                }
            }
            _ if at_it => {
                self.apps.theirs = Some((shown, since_us));
                return;
            }
            Some((left, came_us)) if self.did_something(&left, came_us, true) => {
                self.comes_to_the_front(left, came_us);
            }
            _ => {}
        }
        self.comes_to_the_front(shown, since_us);
    }

    fn comes_to_the_front(&mut self, shown: Shown, since_us: Micros) {
        let pid = shown.front.pid;
        let left = self.apps.now.replace(shown);
        if let Some(left) = left.filter(|left| left.front.pid != pid) {
            match self.is_nobody_at_work() {
                true => self.records.hold_picture(left.picture, APP_LEFT.into()),
                false => self.records.keep(left.picture, APP_LEFT.into()),
            }
            self.apps.before = Some(left);
            self.apps.since_us = since_us;
        }
    }

    /// Whether something was done in this app since then: while it is in front, what its picture shows;
    /// once it is left, all but the last, which led away from it.
    fn did_something(&self, app: &Shown, since_us: Micros, left: bool) -> bool {
        let mut did = self.did();
        did.retain(|(at_us, track)| *at_us >= since_us && track.front == Some(app.front.pid));
        if left {
            did.pop();
        }
        did.iter().any(|(_, track)| {
            !matches!(track.action, Action::Open { .. })
                && (left || track.shows_by(app.captured_us))
        })
    }

    /// What was done to the computer, the first first.
    fn did(&self) -> Vec<(Micros, &Track)> {
        let mut did: Vec<(Micros, &Track)> = (self.world.actions.values())
            .filter(|track| !matches!(track.action, Action::Wait { .. }))
            .filter_map(|track| Some((track.posted_us()?.0, track)))
            .collect();
        did.sort_by_key(|(at_us, _)| *at_us);
        did
    }

    /// Whether what comes to the front now is the user's doing and not the task's: they took over, or
    /// it waits, for them, for a job, for a policy to be written or for something to happen, and nothing that it did is under way.
    fn user_is_at_it(&self) -> bool {
        let state = self.task.as_ref().map(|task| task.state);
        let waits = matches!(
            state,
            Some(TaskState::WaitingUser | TaskState::Paused { .. } | TaskState::Watching { .. })
        );
        matches!(self.right.holder(), Party::User {})
            || waits && !self.world.actions.values().any(Track::open)
            || self.waits_for_a_job()
            || self.policy_is_written()
            || self.gives_way_for_a_question().is_some()
    }

    /// The windows of this very app are not, nor those of the apps the user keeps out of it, nor
    /// one on another display.
    fn is_on_the_picture(&self, front: &Frontmost, display: u32) -> bool {
        let kept_out = &self.config.capture.excluded_apps;
        front.pid != i64::from(std::process::id())
            && !(front.bundle_id.as_ref()).is_some_and(|app| kept_out.contains(app))
            && self.screens.shows_the_front(display)
    }

    pub(in crate::session) fn app_before(&self) -> Option<Before> {
        let shown = self.apps.before.clone()?;
        let mut did = self.did();
        did.retain(|(at_us, _)| *at_us < self.apps.since_us);
        // What the last one did is that the next app is in front.
        did.pop();
        let late = did
            .iter()
            .any(|(_, track)| !track.shows_by(shown.captured_us));
        Some(Before { shown, late })
    }
}

impl Track {
    /// Whether a frame captured at `at_us` shows what came of it.
    fn shows_by(&self, at_us: Micros) -> bool {
        let changed = self.settled.as_ref().and_then(|one| one.first_change_us);
        self.posted_us().is_some_and(|(_, end_us)| end_us <= at_us)
            && !self.unsettled()
            && changed.is_none_or(|changed_us| changed_us <= at_us)
    }
}
