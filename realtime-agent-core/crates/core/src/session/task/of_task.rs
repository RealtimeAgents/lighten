//! What belongs to one task. All of it is made anew, whole, when a task begins ([`Task::new`],
//! [`Mind::new`]), so that nothing of one is left for the next. What belongs to the session stays
//! there, whichever task is under way: the screen, the microphone, the gate, Live's connection
//! with the policy it keeps for itself, and what is kept of the tasks before.

use std::collections::VecDeque;
use std::time::Duration;

use ra_protocol::FrameId;
use ra_words::Wording;
use tokio::time::Instant;

use super::{awaited, keep_going, limits, wait};
use crate::config::{AgentConfig, Config};
use crate::goals::Goals;
use crate::retry::Retry;
use crate::session::members::info;
use crate::session::request::replies::InLines;
use crate::session::request::tell::Mail;
use crate::session::screen::recent;
use crate::session::user::stands;
use crate::session::{Exchange, Last, Run};
use crate::{Phase, StoppedBy, TaskPhase};

pub(in crate::session) struct Task {
    pub(in crate::session) id: u64,
    pub(in crate::session) text: String,
    /// A client outside the shell gave it, not the user.
    pub(in crate::session) by_client: bool,
    /// Live gave it, in words of its own.
    pub(in crate::session) by_live: bool,
    /// What the user said after starting it.
    pub(in crate::session) user: Vec<String>,
    /// What its agents wrote with `remember`, oldest first; at most [`crate::prompt::NOTES_KEPT`].
    pub(in crate::session) remembered: Vec<String>,
    /// The list of a persistent task (`keep_going.rs`), and how many actions its agents had sent
    /// when it last changed.
    pub(in crate::session) goals: Goals,
    pub(super) listed_actions: u32,
    pub(in crate::session) state: TaskState,
    /// Actions in a row whose input the system refused.
    pub(in crate::session) refused_inputs: u32,
    /// What its agents showed the user with `say` and `ask`, oldest first.
    pub(in crate::session) said: Vec<String>,
    /// How many actions its agents sent.
    pub(in crate::session) actions: u32,
    /// The lines of the last ones that were carried out, oldest first: for the task after it
    /// (`earlier.rs`).
    pub(in crate::session) done: VecDeque<String>,
    pub(in crate::session) began: Instant,
    /// How long it has waited for the user's answer to a question of an agent's, in all, and
    /// since when it waits now: the time it ran is the time since it began less these.
    pub(in crate::session) waited: Duration,
    pub(in crate::session) waiting_since: Option<Instant>,
    /// Since when there is no way to its model ([`crate::session::request::trouble`]).
    pub(in crate::session) away_since: Option<Instant>,
    /// What the user was asked in words and has not answered ([`Task::asks_in_words`]).
    pub(in crate::session) questions: Vec<String>,
    /// What the user does while one of these stands (`stands.rs`).
    pub(in crate::session) reach: Option<stands::Reach>,
    /// What is heard next of their doing they typed into the app's own box.
    pub(in crate::session) own_box: bool,
    /// When its last action was carried out, or the last question asked, or it was let go on.
    pub(in crate::session) idle_since: Instant,
    /// Its agents are asked over a frame that came after this: the screen before it is no guide.
    pub(in crate::session) look_after: Option<Instant>,
    /// What it waits for to show (`awaited.rs`).
    pub(in crate::session) awaits: awaited::Watches,
    /// What it has used of its limits (`limits.rs`).
    pub(in crate::session) used: limits::Used,
    /// How many of its `done`s were found not finished (`judge.rs`).
    pub(in crate::session) said_no: u32,
    /// A large change has cut a reply since the last action was sent: the next one is read
    /// whatever the screen does. A screen that keeps changing by itself would otherwise cut every
    /// reply of a model that is slow to begin; the gate still checks the action's target.
    pub(in crate::session) replanned: bool,
    /// What failed of the code the user added, in words for them, while the task is paused for it.
    pub(in crate::session) broke: Wording,
    /// How it ended, with what text and when.
    pub(in crate::session) ended: Option<(TaskPhase, String, Instant)>,
}

impl Task {
    /// The action of this line was carried out; of all of them the last `most` are kept.
    pub(in crate::session) fn did(&mut self, line: &str, most: usize) {
        self.done.push_back(line.to_string());
        while self.done.len() > most {
            self.done.pop_front();
        }
    }

    /// As the shell is told it.
    pub(in crate::session) fn phase(&self) -> Phase {
        match (self.state, &self.ended) {
            (TaskState::Running | TaskState::Watching { .. }, _) => Phase::Running,
            (TaskState::WaitingUser, _) => Phase::Asking,
            (TaskState::Paused { .. }, _) => Phase::Paused,
            (TaskState::Ended, Some((TaskPhase::Done, ..))) => Phase::Done,
            (TaskState::Ended, Some((TaskPhase::Stopped(_), ..))) => Phase::Stopped,
            (TaskState::Ended, _) => Phase::Failed,
        }
    }

    pub(in crate::session) fn new(id: u64, text: String, began: Instant) -> Self {
        Self {
            id,
            text,
            by_client: false,
            by_live: false,
            user: Vec::new(),
            remembered: Vec::new(),
            goals: Goals::default(),
            listed_actions: 0,
            state: TaskState::Running,
            refused_inputs: 0,
            said: Vec::new(),
            actions: 0,
            done: VecDeque::new(),
            began,
            waited: Duration::ZERO,
            waiting_since: None,
            away_since: None,
            questions: Vec::new(),
            reach: None,
            own_box: false,
            idle_since: began,
            look_after: None,
            awaits: awaited::Watches::default(),
            used: limits::Used::default(),
            said_no: 0,
            replanned: false,
            broke: Wording::default(),
            ended: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::session) enum TaskState {
    Running,
    /// Deliberately idle. Task limits keep ticking, the model and stuck detector do not.
    Watching {
        until: Instant,
        /// The place whose change wakes it, and when the picture came that the watch was written on.
        region: Option<(ra_protocol::Rect, Instant)>,
    },
    /// An agent asked the user something.
    WaitingUser,
    /// It stands still until the user says that it goes on (`pause.rs`): why, and
    /// when it ends without a word from them.
    Paused {
        number: u64,
        by: StoppedBy,
        until: Instant,
    },
    Ended,
}

/// What an agent has of the task under way: what it was told and did, what it is reading, what it
/// waits for.
pub(in crate::session) struct Mind {
    /// What it is to be told and has not been.
    pub(in crate::session) mail: Mail,
    /// How much of the task's `user` it has been shown.
    pub(in crate::session) seen_user: usize,
    /// Earlier requests' text and what it replied, oldest first.
    pub(in crate::session) exchanges: VecDeque<Exchange>,
    /// The replies before those.
    pub(in crate::session) in_lines: InLines,
    /// The reply being read.
    pub(in crate::session) run: Option<Run>,
    /// Its latest reply, once read.
    pub(in crate::session) last: Option<Last>,
    /// When it is asked next.
    pub(in crate::session) next: When,
    /// A watch was over since its last request.
    pub(in crate::session) came: bool,
    /// How many of its requests in a row came to nothing, and which model it is asked with.
    pub(in crate::session) retry: Retry,
    /// Actions it was told had no result yet; it is told when they have one.
    pub(in crate::session) unresolved: Vec<String>,
    /// What its `recent` gave, to go with its next request.
    pub(in crate::session) sheet: Option<recent::Sheet>,
    /// The newest frame its `recent` has shown it in this task.
    pub(in crate::session) recent_seen: Option<FrameId>,
    /// Its `wait MS still` or `wait MS for TEXT`, until it is over (`wait.rs`).
    pub(in crate::session) waiting: Option<wait::Waiting>,
    /// What it did and was told, when it is a team that thinks (`info.rs`).
    pub(in crate::session) thought: info::Thought,
}

/// When an agent is asked next: when there is something it has not seen, or a little time has
/// passed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::session) enum When {
    /// Once what its last reply set off is at rest and a frame shows it.
    Rest,
    /// At once: there is something for it that no frame brings.
    Now,
    /// Nothing came of the last request. At this time; where there is a second, as soon as the
    /// screen has changed since then.
    Later {
        at: Instant,
        changed: Option<Instant>,
    },
}

impl Mind {
    /// It is asked at once, unless it is asked later because nothing came of the last request.
    pub(in crate::session) fn wakes(&mut self) {
        if self.next == When::Rest {
            self.next = When::Now;
        }
    }

    /// It is asked later no longer.
    pub(in crate::session) fn waits_no_more(&mut self) {
        if matches!(self.next, When::Later { .. }) {
            self.next = When::Rest;
        }
    }

    /// Something came of its last reply.
    pub(in crate::session) fn moved(&mut self) {
        self.retry.moved();
        self.waits_no_more();
    }

    pub(in crate::session) fn new(config: &Config, agent: &AgentConfig) -> Self {
        Self {
            mail: Mail::default(),
            seen_user: 0,
            exchanges: VecDeque::new(),
            in_lines: InLines::default(),
            run: None,
            last: None,
            next: When::Rest,
            came: false,
            retry: keep_going::retry(config, agent),
            unresolved: Vec::new(),
            sheet: None,
            recent_seen: None,
            waiting: None,
            thought: info::Thought::default(),
        }
    }
}
