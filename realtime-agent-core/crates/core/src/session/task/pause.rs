//! A persistent task paused: the user took the mouse and the keyboard, or it cannot go on
//! without them. A task of either kind is paused when it has come to a limit (`limits.rs`) or when
//! code the user added to it failed. Nothing of it runs until the user says that it goes on, with
//! the card's button or in words, which its model reads (`pause_talk.rs`); left alone it ends, and
//! says how its list stands.

use std::time::Duration;

use ra_protocol::{PauseAnswer, PauseAnswered};
use ra_words::{Wording, say};
use serde_json::json;
use tokio::time::Instant;

use super::breaks::Break;
use crate::progress::Step;
use crate::session::request::tell::Whom;
use crate::session::{Session, Task, TaskState, Timer};
use crate::{StoppedBy, TaskPhase};

/// How long the screen may stay unseen before a persistent task is paused: a capture that gave
/// one blank sample, or starts anew after a change of the displays, is back sooner.
const UNSEEN_FOR: Duration = Duration::from_secs(10);

impl Session {
    pub(in crate::session) fn paused(&self) -> bool {
        matches!(
            self.task.as_ref().map(|task| task.state),
            Some(TaskState::Paused { .. })
        )
    }

    /// What ends an ordinary task under way came to a persistent one: it is paused, or looks at
    /// the screen anew.
    pub(in crate::session) fn keeps_on(&mut self, by: StoppedBy) {
        if by != StoppedBy::Displays {
            return self.pause(by);
        }
        let why = &say!("why.displays");
        self.policy_held(why);
        if self.watching() {
            self.wake_watch(why, |_| true);
        } else {
            self.drop_watches(why, |_| true);
            self.reset_after_wait();
            let note = format!("While you worked, {why}. Look at the new screenshot.");
            self.tell(Whom::Acts, note);
        }
        self.await_new_frame();
    }

    /// The task begins anew from here: no agent is asked over a screenshot that came before.
    fn await_new_frame(&mut self) {
        let task = self.task.as_mut().expect("the caller has one");
        let now = Instant::now();
        task.look_after = Some(now);
        task.idle_since = now;
    }

    /// Code the user added failed, as `text` tells them: the task it has a part in stands still
    /// until they say that it goes on.
    pub(in crate::session) fn breaks(&mut self, text: Wording) {
        match self.task.as_ref().map(|task| task.state) {
            // They read what came first.
            Some(TaskState::Paused { .. }) => {}
            None | Some(TaskState::Ended) => self.notice(text),
            Some(_) => {
                self.task.as_mut().expect("seen above").broke = text;
                self.pause(StoppedBy::Broke);
            }
        }
    }

    /// The number of the pause there is.
    pub(in crate::session) fn pause_now(&self) -> Option<u64> {
        match self.task.as_ref()?.state {
            TaskState::Paused { number, .. } => Some(number),
            _ => None,
        }
    }

    pub(in crate::session) fn pause(&mut self, by: StoppedBy) {
        let text = self.stopped_in_words(by);
        let wait = Duration::from_secs_f64(self.config.persistent_pause_s);
        let now = Instant::now();
        let limit = (self.task.as_ref()).and_then(Task::at_limit);
        self.break_off(Break::Pause);
        self.next_pause += 1;
        let number = self.next_pause;
        let task = self.task.as_mut().expect("the caller has one");
        task.state = TaskState::Paused {
            number,
            by,
            until: now + wait,
        };
        // A question to the user may stand already: one wait, not two.
        task.waiting_since.get_or_insert(now);
        let (id, standing) = (task.id, task.goals.standing());
        self.after(wait, Timer::Tick);
        let mut record = json!({
            "kind": "task", "event": "pause", "task": id, "pause": number, "by": by, "text": text,
        });
        if let Some(limit) = limit {
            record["limit"] = json!(limit);
        }
        self.record(record);
        self.step(
            id,
            Step::Pause {
                pause: number,
                by,
                text,
                done: standing.done,
                left: standing.left,
                timeout_ms: wait.as_millis() as u64,
                limit,
            },
        );
    }

    /// The user pressed Continue or End. The task may have ended while they did, or gone on and
    /// been paused anew: that is another question than the one they answered.
    pub(in crate::session) fn on_pause_answered(&mut self, answered: PauseAnswered) {
        if self.pause_now() != Some(answered.pause) {
            return;
        }
        match answered.answer {
            PauseAnswer::Continue => {
                self.talk_continued();
                self.resume();
            }
            PauseAnswer::End => {
                let text = self.stopped_in_words(StoppedBy::User);
                self.end_task(TaskPhase::Stopped(StoppedBy::User), text);
            }
        }
    }

    /// The user lets the paused task go on.
    pub(in crate::session) fn resume(&mut self) {
        let task = self.task.as_ref().expect("the caller saw it paused");
        let (id, state) = (task.id, task.state);
        let TaskState::Paused { by, .. } = state else {
            unreachable!("the caller saw it paused");
        };
        let now = Instant::now();
        let since = task.waiting_since.expect("a paused task waits");
        self.goes_past_the_limit();
        self.goes_on();
        self.await_new_frame();
        if let Some(down) = &mut self.capture_down {
            down.since = now;
            self.after(UNSEEN_FOR, Timer::Tick);
        }
        self.troubles_over();
        self.reset_after_wait();
        let meanwhile = self.said_meanwhile();
        let note = format!(
            "The task was paused for {}: {}. The user lets it go on now, and may have changed \
             things meanwhile, also what the list has as done: look at the new screenshot before \
             you act.{meanwhile}",
            in_words((now - since).as_secs()),
            by.in_words(),
        );
        self.tell(Whom::Acts, note);
        self.live_resumed();
        self.record(json!({"kind": "task", "event": "resume", "task": id}));
        self.step(id, Step::Resume {});
        self.take_up_the_talk();
        self.asks_again();
    }

    /// The user said something to the paused task, or was answered: they have the whole time
    /// again.
    pub(in crate::session) fn waits_anew(&mut self) {
        let wait = Duration::from_secs_f64(self.config.persistent_pause_s);
        let task = self.task.as_mut().expect("a task is paused");
        let TaskState::Paused { until, .. } = &mut task.state else {
            unreachable!("the caller saw it paused");
        };
        *until = Instant::now() + wait;
        let id = task.id;
        self.after(wait, Timer::Tick);
        let timeout_ms = wait.as_millis() as u64;
        self.step(id, Step::Waits { timeout_ms });
    }

    /// A pause nobody answered ends the task; a screen that stays unseen pauses a persistent one.
    pub(in crate::session) fn mind_the_pause(&mut self) {
        let now = Instant::now();
        match self.task.as_ref().map(|task| task.state) {
            Some(TaskState::Paused { by, until, .. }) if now >= until => {
                let time = in_words(self.config.persistent_pause_s as u64);
                let waited = say!("end.waited", time = time);
                let text = self.stopped_in_words(by).then(waited);
                self.end_task(TaskPhase::Stopped(by), text);
            }
            Some(TaskState::Paused { .. }) => self.mind_the_talk(now),
            Some(TaskState::Running | TaskState::Watching { .. })
                if self.rules().pauses
                    && (self.capture_down.as_ref())
                        .is_some_and(|down| now >= down.since + UNSEEN_FOR) =>
            {
                self.pause(StoppedBy::ScreenUnseen);
            }
            _ => {}
        }
    }

    /// The screen is seen no more since `at_us` on the shell's clock, `why` says why. Told again
    /// while it is not seen, it is the same time without a screen.
    pub(in crate::session) fn capture_stopped(&mut self, why: Option<Wording>, at_us: u64) {
        if let Some(down) = &mut self.capture_down {
            down.at_us = at_us;
            down.why = why;
            return;
        }
        self.capture_down = Some(Unseen {
            since: Instant::now(),
            at_us,
            why,
        });
        self.after(UNSEEN_FOR, Timer::Tick);
    }

    /// A picture was taken at `at_us` on the shell's clock: one from after the capture stopped
    /// says that the screen is seen again, whether or not the shell says so too.
    pub(in crate::session) fn seen_again(&mut self, at_us: u64) {
        self.capture_down.take_if(|down| at_us >= down.at_us);
    }
}

/// The screen is not seen.
pub(in crate::session) struct Unseen {
    pub(in crate::session) since: Instant,
    /// When the shell last said so, on its clock: a picture from before may still be on its way.
    at_us: u64,
    pub(in crate::session) why: Option<Wording>,
}

/// A length of time, whole minutes as such.
pub(in crate::session) fn in_words(seconds: u64) -> Wording {
    match (seconds, seconds / 60, seconds % 60) {
        (60.., minutes, 0) => say!("time.minutes", count = minutes),
        _ => say!("time.seconds", count = seconds),
    }
}
