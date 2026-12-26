//! What stands before the user, and what waits for it.
//!
//! A question before an action ([`Track::asked`]) holds that action, and with it the agent whose it
//! is: until the user has answered there is nothing new to decide. Asked again meanwhile, a model
//! takes its click for one that did not work, writes it a second time, or asks in words whether to
//! go on. It is asked only when something comes that the task waits for, and reads then that the
//! user is being asked. Nor is the right to act given up, which would take the question and the
//! action back.
//!
//! A question in words, beside which a persistent task goes on (`keep_going.rs`), is answered over the
//! app's own box. Reaching for that is no taking back of the machine: the first key the user does
//! something with is not yet known to be the start key, so what they do counts as taking over only
//! when that key has not come by [`REACHES`]. Nor is typing into the box. Whatever else they do once
//! it was opened is: they left it, and work at something of their own.

use std::time::Duration;

use ra_protocol::{Hotkey, HotkeyName, KeyPhase};
use tokio::time::Instant;

use crate::StoppedBy;
use crate::session::{Session, Task, TaskState, Timer, Track};

/// So soon after the first of its modifiers the start key is down.
const REACHES: Duration = Duration::from_secs(1);
/// For so long after their last key or click the user is taken to be answering still.
const ANSWERS: Duration = Duration::from_secs(30);

/// What the user does while a question in words stands.
#[derive(Debug, Clone, Copy)]
pub(in crate::session) enum Reach {
    /// Something, since then: the start key may follow.
    Touched(Instant),
    /// They are answering: the box was opened, and then they last typed into it.
    Answers { opened: Instant, last: Instant },
}

impl Track {
    /// Whether it waits for the user's word, or is being done after it.
    fn stands(&self) -> bool {
        self.asked && self.open()
    }
}

impl Session {
    /// The action of the task under way that waits for the user's word, until it is over.
    pub(in crate::session) fn asked_about(&self) -> Option<&Track> {
        let task = self.task.as_ref()?;
        let mut tracks = self.world.actions.values();
        tracks.find(|track| track.task == task.id && track.stands())
    }

    /// The same until the user has answered and it is done or not.
    fn unanswered(&self) -> Option<&Track> {
        self.asked_about().filter(|track| track.fin.is_none())
    }

    /// Whether a question about an action stands before the user.
    pub(in crate::session) fn is_asking(&self) -> bool {
        self.unanswered().is_some()
    }

    /// What its model reads of that in a request made for another reason.
    pub(in crate::session) fn stands_told(&self) -> String {
        self.unanswered().map_or(String::new(), |track| {
            format!(
                "\nThe user is being asked now about your `{}`, and it is done as soon as they say \
                 yes. There is nothing to do about it: do not write it again, and do not ask \
                 whether to go on.",
                track.line
            )
        })
    }

    /// Whether `line` is what the user is being asked about.
    pub(in crate::session) fn asks_already(&self, line: &str) -> bool {
        self.asked_about().is_some_and(|track| track.line == line)
    }

    /// Whether something came for agent `i` while an action waits for the user's word: their own
    /// words, what became of a job, the end of a watch, or a note of another agent's.
    pub(in crate::session) fn came_meanwhile(&self, i: usize, task: &Task) -> bool {
        let mind = &self.agents[i].mind;
        task.user.len() > mind.seen_user
            || mind.came
            || mind.mail.has_words()
            || !self.jobs.news.is_empty()
    }

    // ---- a question in words ----

    /// Whether the user is asked something in words that the task goes on beside.
    fn wonders(&self) -> bool {
        self.rules().goes_on_alone
            && self.task.as_ref().is_some_and(|task| {
                matches!(task.state, TaskState::Running | TaskState::Watching { .. })
                    && !task.questions.is_empty()
            })
    }

    /// Whether the user may be answering: nothing is done under their hands.
    pub(in crate::session) fn is_reached_for(&self) -> bool {
        self.task.as_ref().is_some_and(|task| task.reach.is_some())
    }

    /// Whether an agent is not asked now for what the user does: nobody while they may be taking over,
    /// and while they answer not the one that acts.
    pub(in crate::session) fn reach_holds(&self, acts: bool) -> bool {
        match self.task.as_ref().and_then(|task| task.reach) {
            Some(Reach::Touched(_)) => true,
            Some(Reach::Answers { .. }) => acts,
            None => false,
        }
    }

    /// The user did something themselves while the agent had the right to act, or while the task
    /// waited: they take over, unless it is to answer, or the agents had let go ([`Session::has_let_go`]).
    pub(in crate::session) fn takes_over(&mut self, had_let_go: bool) {
        if !self.wonders() {
            let runs = |task: &Task| matches!(task.state, TaskState::Running);
            if had_let_go && self.task.as_ref().is_some_and(runs) {
                self.client_stops(StoppedBy::Takeover);
                return;
            }
            return self.stop_task(StoppedBy::Takeover);
        }
        let now = Instant::now();
        let task = self.task.as_mut().expect("seen above");
        task.idle_since = now;
        let own_box = std::mem::take(&mut task.own_box);
        let (reach, wait) = match task.reach {
            // The start key itself may be told after what it does.
            Some(Reach::Answers { opened, .. }) if own_box || now < opened + REACHES => {
                (Reach::Answers { opened, last: now }, ANSWERS)
            }
            Some(Reach::Touched(at)) => (Reach::Touched(at), REACHES),
            _ => (Reach::Touched(now), REACHES),
        };
        task.reach = Some(reach);
        self.after(wait, Timer::Tick);
    }

    /// The user did something, and whether they typed it into the app's box, whichever way that was
    /// opened. What comes of it is heard next: here ([`Session::takes_over`]), or from the gate.
    pub(in crate::session) fn types(&mut self, own_box: bool) {
        if !self.wonders() {
            return;
        }
        let task = self.task.as_mut().expect("seen above");
        task.own_box = own_box;
        if own_box {
            let last = Instant::now();
            let opened = match task.reach {
                Some(Reach::Answers { opened, .. }) => opened,
                _ => last,
            };
            task.reach = Some(Reach::Answers { opened, last });
        }
    }

    /// The start key opens the app's box, and the talk key listens.
    pub(in crate::session) fn answers_with(&mut self, hotkey: &Hotkey) {
        let opens = matches!(hotkey.key, HotkeyName::Start | HotkeyName::Talk);
        if opens && hotkey.phase == KeyPhase::Down && self.wonders() {
            let now = Instant::now();
            let task = self.task.as_mut().expect("seen above");
            task.reach = Some(Reach::Answers {
                opened: now,
                last: now,
            });
            self.after(ANSWERS, Timer::Tick);
        }
    }

    /// The user has said what they reached for.
    pub(in crate::session) fn reach_over(&mut self) {
        if let Some(task) = &mut self.task {
            task.reach = None;
        }
    }

    pub(in crate::session) fn mind_the_reach(&mut self) {
        let now = Instant::now();
        let Some(reach) = self.task.as_ref().and_then(|task| task.reach) else {
            return;
        };
        let (over, took) = match reach {
            Reach::Touched(at) => (now >= at + REACHES, true),
            Reach::Answers { last, .. } => (now >= last + ANSWERS, false),
        };
        if over {
            self.task.as_mut().expect("seen above").reach = None;
            if took {
                self.stop_task(StoppedBy::Takeover);
            }
        }
    }
}
