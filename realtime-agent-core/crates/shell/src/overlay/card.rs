//! What is on the card, and what of it keeps it on the screen and makes it take clicks.

use ra_core::now::Kind as Line;
use ra_core::{MemoryEvent, Phase, PolicyEvent, Progress, Step, What};
use ra_protocol::Micros;
use serde::Deserialize;

/// What the overlay goes by of a step: as the core's own ([`Progress`]) or as that is written.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Seen {
    pub task: u64,
    pub phase: Phase,
    #[serde(flatten)]
    kind: Kind,
    #[serde(default)]
    now: Option<Now>,
}

/// What the task is doing after it, as far as that says whose the mouse is.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
struct Now {
    kind: Line,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
enum Kind {
    Start {
        #[serde(default)]
        what: Option<What>,
    },
    Ask,
    User,
    End,
    Policy {
        event: PolicyEvent,
    },
    PolicyAsk {
        question: u64,
    },
    PolicyKeep {
        question: u64,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    PolicyAnswered {
        question: u64,
    },
    PolicyWaits {
        question: u64,
    },
    Memory {
        event: MemoryEvent,
    },
    #[serde(other)]
    Other,
}

impl From<&Progress> for Seen {
    fn from(step: &Progress) -> Self {
        let kind = match step.step {
            Step::Start { what, .. } => Kind::Start { what: Some(what) },
            Step::Ask { .. } => Kind::Ask,
            Step::User { .. } => Kind::User,
            Step::End { .. } => Kind::End,
            Step::Policy { event, .. } => Kind::Policy { event },
            Step::PolicyAsk { question, .. } => Kind::PolicyAsk { question },
            Step::PolicyKeep {
                question,
                timeout_ms,
                ..
            } => Kind::PolicyKeep {
                question,
                timeout_ms: timeout_ms.map(u64::from),
            },
            Step::PolicyAnswered { question, .. } => Kind::PolicyAnswered { question },
            Step::PolicyWaits { question } => Kind::PolicyWaits { question },
            Step::Memory { event, .. } => Kind::Memory { event },
            _ => Kind::Other,
        };
        Self {
            task: step.task,
            phase: step.phase,
            kind,
            now: step.now.as_ref().map(|now| Now { kind: now.kind }),
        }
    }
}

impl Seen {
    /// What became of a policy with it.
    pub fn policy(&self) -> Option<PolicyEvent> {
        match self.kind {
            Kind::Policy { event } => Some(event),
            _ => None,
        }
    }

    /// The task is neither over nor paused after it.
    pub fn is_under_way(&self) -> bool {
        matches!(self.phase, Phase::Running | Phase::Asking)
    }

    /// Its agent has the mouse after it: it waits neither for the user's answer nor for a policy that is
    /// being written, while none acts (`policy_acts`).
    pub fn has_the_mouse(&self, policy_acts: bool) -> bool {
        let line = self.now.map(|now| now.kind);
        let waits = line == Some(Line::Question) || line == Some(Line::Policy) && !policy_acts;
        self.phase == Phase::Running && !waits
    }
}

#[derive(Debug)]
pub struct Card {
    /// It is on the screen when no task runs too, on its idle line.
    pub has_bar: bool,
    task: Option<(u64, Phase)>,
    /// What came last that is no task, such as an instant command. It has steps as a task has, and nothing
    /// of it is on the card: the last task's result stays. Only its first step says what it is.
    operation: Option<u64>,
    /// By the user's ×.
    pub closed: bool,
    pub asks: bool,
    /// The question about a policy that is on it, while the agent leaves the mouse to the user.
    policy: Option<u64>,
    /// Something asked in words is on it, which the user answers with their next ones.
    words: bool,
    pub driver: bool,
    /// As wide and as tall as its page says, which is 0 before it has something to show.
    pub size: [f64; 2],
}

impl Card {
    pub fn new(has_bar: bool) -> Self {
        Self {
            has_bar,
            task: None,
            operation: None,
            closed: false,
            asks: false,
            policy: None,
            words: false,
            driver: false,
            size: [0.0; 2],
        }
    }

    pub fn take(&mut self, step: &Seen) {
        if let Kind::Start {
            what: Some(What::Operation),
        } = step.kind
        {
            self.operation = Some(step.task);
        }
        if self.operation == Some(step.task) {
            return;
        }
        let is_another = self.task() != Some(step.task);
        // What Live does while it talks is over after each thing, and goes on with the next.
        let goes_on = step.phase == Phase::Running && self.is_over();
        self.task = Some((step.task, step.phase));
        if is_another || goes_on {
            self.closed = false;
        }
        if is_another {
            self.policy = None;
            self.words = false;
        }
        let is_paused = step.phase == Phase::Paused;
        match step.kind {
            Kind::Ask => self.words = true,
            // While it is paused what the user says is no answer to what was asked before.
            Kind::User if !is_paused => self.words = false,
            Kind::End => self.words = false,
            Kind::PolicyAsk { question } => self.policy = Some(question),
            // Without a time the task goes on beside the question.
            Kind::PolicyKeep {
                question,
                timeout_ms,
            } => self.policy = timeout_ms.map(|_| question),
            // One about the user's memory comes once the task is over, when the card takes clicks anyway.
            Kind::Memory {
                event: MemoryEvent::Asks,
            } => self.policy = None,
            Kind::PolicyAnswered { question } | Kind::PolicyWaits { question } => {
                self.policy.take_if(|asks| *asks == question);
            }
            _ => {}
        }
        let is_asked = matches!(
            step.kind,
            Kind::Ask
                | Kind::PolicyAsk { .. }
                | Kind::PolicyKeep { .. }
                | Kind::Memory {
                    event: MemoryEvent::Asks
                }
        );
        // It is answered on the card, and so is a pause.
        if is_asked || is_paused {
            self.closed = false;
        }
    }

    pub fn task(&self) -> Option<u64> {
        self.task.map(|(task, _)| task)
    }

    fn phase(&self) -> Option<Phase> {
        self.task.map(|(_, phase)| phase)
    }

    /// A task's line or its result is on it.
    pub fn shows_task(&self) -> bool {
        self.task.is_some() && !self.closed
    }

    pub fn is_shown(&self) -> bool {
        self.has_bar || self.asks || self.shows_task()
    }

    fn is_over(&self) -> bool {
        let phase = self.phase();
        matches!(phase, Some(Phase::Done | Phase::Failed | Phase::Stopped))
    }

    pub fn is_running(&self) -> bool {
        self.phase() == Some(Phase::Running)
    }

    /// The user's next words answer a question that is on it.
    pub fn asks_in_words(&self) -> bool {
        self.words && self.shows_task()
    }

    pub fn question_is_seen(&self) -> bool {
        self.asks && self.size[1] > 0.0
    }

    pub fn takes_answers(&self) -> bool {
        self.phase() == Some(Phase::Paused) || self.policy.is_some()
    }

    pub fn passes_clicks(&self) -> bool {
        self.shows_task() && self.is_running() && !self.asks && self.policy.is_none()
    }

    pub fn has_task_at_work(&self) -> bool {
        let phase = self.phase().filter(|_| self.shows_task());
        matches!(phase, Some(Phase::Running | Phase::Asking | Phase::Paused))
    }
}

/// For how long presses on the card are answers: while it asks, and after that for as long as the second
/// press of a double click may take, which would pause the task that has just gone on.
#[derive(Debug, Default)]
pub struct Answers {
    asks: bool,
    until: Option<Micros>,
}

impl Answers {
    pub fn stand(&mut self, asks: bool, now: Micros, double_click_us: Micros) {
        if asks {
            self.until = None;
        } else if self.asks {
            self.until = Some(now + double_click_us);
        }
        self.asks = asks;
    }

    pub fn end(&mut self, now: Micros) {
        self.until.take_if(|until| now >= *until);
    }

    pub fn are_open(&self) -> bool {
        self.asks || self.until.is_some()
    }

    pub fn until(&self) -> Option<Micros> {
        self.until
    }
}
