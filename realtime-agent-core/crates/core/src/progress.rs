//! What the user sees of a task as it goes: one [`Progress`] for each step, sent in the order the
//! steps happen, for the shell to show (the progress card). A step holds the ids, times and
//! reasons the session's records have, and what the task is doing after it ([`crate::now`]); only the
//! steps of the task under way, or of the one that ended last, are sent.

use ra_model::Trouble;
use ra_policy::Shows;
use ra_policy::shelf::Told;
use ra_protocol::{
    About, Asker, ConfirmationState, Point, PolicyAnswer, Reason, ReceiptStatus, Way,
};
use ra_words::Wording;
use serde::{Deserialize, Serialize};

use crate::now::Now;
use crate::{AtLimit, StoppedBy};

/// One step of a task.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Progress {
    /// The task it belongs to.
    pub task: u64,
    /// When it happened: milliseconds on the core's clock from the session's start, as the
    /// records' `core_ms`.
    pub core_ms: f64,
    /// How the task stands after it.
    pub phase: Phase,
    #[serde(flatten)]
    pub step: Step,
    /// What the task is doing after it, in one line; left out once the task is over, and of an
    /// operation ([`What::Operation`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub now: Option<Box<Now>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Its agents work at it.
    Running,
    /// An agent asked the user something with `ask` and waits for the answer.
    Asking,
    /// Nothing is done until the user says that it goes on ([`Step::Pause`]).
    Paused,
    Done,
    /// The model said it cannot be done, or the session gave up on it.
    Failed,
    /// It was stopped before its end: the user took over or stopped it, a permission was taken
    /// away, the displays changed, or a client outside the shell stopped it. Its end step says
    /// which, in words.
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum Step {
    /// The task began with the user's text.
    Start { what: What, text: String },
    /// The user said more while it was under way.
    User { text: String },
    /// A request went to a model.
    Request {
        reply_id: String,
        agent: String,
        /// The model's name in the configuration; empty, and left out, for an agent that has none.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        model: String,
        /// What the user reads for it ([`ra_model::Model::called`]); left out where that is `model`.
        #[serde(skip_serializing_if = "Option::is_none")]
        called: Option<String>,
        kind: RequestKind,
        /// The request a backup stands in for, the reply a check is about, or the one that wrote
        /// the watch.
        #[serde(skip_serializing_if = "Option::is_none")]
        of: Option<String>,
    },
    /// The first text of the reply arrived.
    FirstText { reply_id: String },
    /// The reply's stream ended, with what it cost when the provider said; or it failed.
    ReplyEnd {
        reply_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        cost_usd: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<Wording>,
    },
    /// The reply is read no further, before its end.
    Cut {
        reply_id: String,
        why: CutReason,
        /// Its request was cancelled, and what it cost stays unknown; otherwise the rest of the
        /// reply still comes, for its cost, and a [`Step::ReplyEnd`] follows.
        cancelled: bool,
    },
    /// An action went to the shell: its line as the model wrote it, and the words in brackets
    /// at its start that say what it acts on, when the model wrote some.
    Action {
        action_id: String,
        reply_id: String,
        /// Whose it is, by the agent's name: several may work at one task, and Live beside them.
        agent: String,
        line: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        /// What it does, as the protocol names the action: `click`, `drag`, `type`, `open`...
        kind: String,
        /// Where it lands on the screen, in global points (the main display's top-left corner
        /// is 0, 0 and y grows downward): the point of a click, a move or a scroll, or a drag's
        /// start and then its end. Empty for an action at the pointer or without a point.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        points: Vec<Point>,
    },
    /// The user is asked before an action, or the question ended (the protocol's
    /// `confirmation`).
    Confirm {
        action_id: String,
        state: ConfirmationState,
        by: Asker,
        text: Wording,
        /// With `shown`: how long the user has to answer.
        #[serde(skip_serializing_if = "Option::is_none")]
        timeout_ms: Option<u32>,
        /// With `shown`, of the shell's own question: the same as facts.
        #[serde(skip_serializing_if = "Option::is_none")]
        about: Option<Box<About>>,
    },
    /// What became of an action at the shell: its last receipt, or the change of holder that
    /// dropped it.
    Result {
        action_id: String,
        status: ReceiptStatus,
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<Reason>,
        #[serde(skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
        /// How the shell carried it out, for an action that reached the machine.
        #[serde(skip_serializing_if = "Option::is_none")]
        way: Option<Way>,
        /// The end of the task took it back: it did not fail, whatever the reason.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        by_end: bool,
    },
    /// The screen after an action that ran, in milliseconds after its last event on the shell's
    /// clock: when it first changed, and when it was at rest.
    Settled {
        action_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        changed_after_ms: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        rest_after_ms: Option<u64>,
        /// Nothing changed soon after it.
        no_change: bool,
        /// The wait for rest ran out while the screen was still changing.
        timed_out: bool,
    },
    /// What is different on the screen since an action that ran; an action that by itself shows
    /// nothing (a wait, a move) has none.
    Effect {
        action_id: String,
        /// Whether anything is, but for what was changing before it.
        changed: bool,
        /// What, in the words the model is told.
        text: String,
    },
    /// An agent showed the user this with `say`. With `instead`, these are the words of a reply
    /// of the acting agent's that held no command: what it wrote in place of one, on one line
    /// and cut to a line or two. The reply still counts as one without a command. Or it is what came of
    /// the user's words to a paused task, which may be words of ours.
    Say {
        text: Wording,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        instead: bool,
    },
    /// The model does not answer: which one it is, as the user reads its name, and what is in the
    /// way. While `waits` the task goes on by itself once it is gone, which the first text of a reply
    /// shows; else the task's end comes next.
    Trouble {
        what: Trouble,
        model: String,
        waits: bool,
        /// How long its provider wants to be left alone, when it says so.
        #[serde(skip_serializing_if = "Option::is_none")]
        back_s: Option<u64>,
    },
    /// An agent asked the user this with `ask`; the task waits for the answer.
    Ask { text: String },
    /// An agent kept a note for the task with `remember`; `new` is false when the task had it.
    Remember { text: String, new: bool },
    /// The shell would not give the right to act: the user's last input is too recent. It is
    /// asked for again shortly.
    ControlRefused {},
    /// The right to act moved from the agent `from` to the agent `agent`, which acts from now on:
    /// why, and in words what made it move (empty when the agent handed it on itself).
    Actor {
        agent: String,
        from: String,
        why: RightMoved,
        detail: Wording,
    },
    /// What becomes of a policy ([`crate::round::Policy`]).
    Policy {
        event: PolicyEvent,
        /// The revision of the policy it is about, and which of its versions that is for the user
        /// ([`ra_policy::Engine::version`]).
        revision: u64,
        version: u64,
        /// With `back` and `better`: the version it is compared with, the one it went back from or
        /// the best of the others; and what that one and the one now did on average, where both have
        /// played.
        #[serde(skip_serializing_if = "Option::is_none")]
        was: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        means: Option<[f64; 2]>,
        /// In words: what the policy says, why it is held, why it is over.
        #[serde(default, skip_serializing_if = "str::is_empty")]
        detail: Wording,
        /// How well it does by its own measure, more is better, when it says so.
        #[serde(skip_serializing_if = "Option::is_none")]
        score: Option<f64>,
    },
    /// How the policy that acts for the task stands, in its own words or by what is counted of it: at
    /// most once a second, when it is other than it was.
    PolicyShows(Shows),
    /// The user is asked whether a policy is to be written, for an agent of the task that asked for
    /// one. They have this long; without an answer it is. [`Step::PolicyAnswered`] says how it ended.
    PolicyAsk {
        /// Its number, by which the user's answer says which question it is to: no other in the
        /// session has it.
        question: u64,
        /// What the policy is to do, in the agent's words.
        text: String,
        /// A kept one for the same work, which may be used in its place.
        #[serde(skip_serializing_if = "Option::is_none")]
        kept: Option<Box<Told>>,
        timeout_ms: u64,
    },
    /// The user is asked whether a policy that is over is kept. The question stands until it is
    /// answered or the next task begins, also when its own is over.
    PolicyKeep {
        question: u64,
        /// The name the shelf knows it by ([`ra_policy::shelf::decide`]).
        name: String,
        policy: Box<Told>,
        /// The one whose place it would take.
        #[serde(skip_serializing_if = "Option::is_none")]
        before: Option<Box<Told>>,
        /// While the task goes on: for so long its agents leave the mouse and the keyboard to the
        /// user. [`Step::PolicyWaits`] says when they do no longer.
        #[serde(skip_serializing_if = "Option::is_none")]
        timeout_ms: Option<u64>,
    },
    /// Nobody has answered the question yet, which stands, and the task goes on beside it.
    PolicyWaits { question: u64 },
    /// Something about the user's memory ([`crate::memory`]) that they can answer: with
    /// [`PolicyAnswer::Drop`] what was kept or let go of is taken back, and what they are asked about is
    /// not kept. It stands until it is answered or the next task begins, also when its own is over.
    Memory {
        event: MemoryEvent,
        question: u64,
        text: String,
    },
    /// It stands no longer.
    MemoryOver { question: u64, answer: PolicyWord },
    /// A question about a policy is over.
    PolicyAnswered { question: u64, answer: PolicyWord },
    /// A job the acting agent handed to a command-line agent ([`crate::CliAgentsConfig`]): it
    /// began, its agent did or said something, or it is over and its agent gone. A task that
    /// ends stops its jobs, so this may come after its [`Step::End`].
    Job {
        /// Its number, by which later steps are about the same job.
        job: u64,
        agent: String,
        state: JobState,
        /// On one line and cut to a line or two: the work when it begins, then what its agent
        /// does or says, and in the end its last words or why it failed.
        text: String,
    },
    /// A persistent task waits for something to show, which the judge is asked about
    /// ([`crate::Config::judge`]): that it does, what the judge said, and that the wait is over.
    /// It may wait for several things at once.
    Watch {
        event: WatchEvent,
        /// Which of the task's it is, from 1.
        number: u64,
        /// What it waits for, in the words of the model that acts.
        text: String,
        /// With an answer: the request it came in, one of the kind [`RequestKind::Watch`].
        #[serde(skip_serializing_if = "Option::is_none")]
        reply_id: Option<String>,
        /// In words: the judge's reason, why it gave no answer, or why the wait is over.
        #[serde(default, skip_serializing_if = "str::is_empty")]
        detail: Wording,
        /// With `waiting`: how long it waits.
        #[serde(skip_serializing_if = "Option::is_none")]
        timeout_ms: Option<u64>,
    },
    /// A persistent task was paused: the user took the mouse or the keyboard, or it cannot go on
    /// without them. So is any task that has come to a limit, or when code the user added to it
    /// failed. `by` and, in words for the user, `text` say which; `done` and `left` are what
    /// the task's list holds. The user has this long to say whether it goes on or ends; then it ends.
    Pause {
        /// Its number, by which the user's answer says which pause it is to: no other in the
        /// session has it.
        pause: u64,
        by: StoppedBy,
        text: Wording,
        done: Vec<String>,
        left: Vec<String>,
        timeout_ms: u64,
        /// The limit it has come to, when that is why ([`crate::Config::limits`]).
        #[serde(skip_serializing_if = "Option::is_none")]
        limit: Option<AtLimit>,
    },
    /// The user said something to the paused task, or its model answered them: it waits this long
    /// from now on.
    Waits { timeout_ms: u64 },
    /// The user let the paused task go on.
    Resume {},
    /// The task ended: with the model's `done` or `fail` text, or what stopped it in words for
    /// the user ("You took over."), after this long, having sent this many actions. Replies
    /// still under way end after it, each with a [`Step::ReplyEnd`]: the reply that said `done`
    /// is still being sent then.
    End {
        text: Wording,
        ms: u64,
        actions: u32,
        /// What stopped it, when it ended as [`Phase::Stopped`].
        #[serde(skip_serializing_if = "Option::is_none")]
        stopped: Option<StoppedBy>,
    },
}

impl Progress {
    /// With what is words of ours as the user reads them. What follows the task elsewhere, a program
    /// or the records, is given the step as it is.
    pub fn shown(mut self) -> Self {
        let shown = |said: &mut Wording| *said = said.shown().into();
        match &mut self.step {
            Step::ReplyEnd { error, .. } => error.iter_mut().for_each(shown),
            Step::Say { text, .. }
            | Step::Confirm { text, .. }
            | Step::Pause { text, .. }
            | Step::End { text, .. } => shown(text),
            Step::Actor { detail, .. }
            | Step::Policy { detail, .. }
            | Step::Watch { detail, .. } => shown(detail),
            _ => {}
        }
        self.now = self.now.map(|now| Box::new(now.shown()));
        self
    }
}

/// What a task is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    /// The user said what is to be reached, and the agents work until it is.
    Goal,
    /// One direct action, or a run of them: an instant command, what the Live agent does while it
    /// talks, the stretch in which a client outside the shell acts. It is over when its actions have
    /// their results, and always has an [`Step::End`], also when none of them was carried out.
    Operation,
    /// All that Live does itself while it talks, as one thing for the user to follow: it ends with each
    /// thing done, and goes on, running again, with the next.
    Talk,
}

/// How a job stands ([`Step::Job`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Running,
    Done,
    /// It could not be started, broke off or gave up.
    Failed,
    /// The model or the task's end stopped it.
    Stopped,
}

/// What becomes of a policy ([`Step::Policy`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyEvent {
    /// It acts from now on, and whoever gave it looks on.
    Began,
    /// Another revision of it acts.
    Changed,
    /// One of before acts again, in the place of another.
    Back,
    /// The one that acts did better than those before it, over the rounds a change is judged by.
    Better,
    /// It says something to whoever looks on.
    Said,
    /// Nothing of it is done until whoever gave it says that it goes on.
    Held,
    /// It does.
    Resumed,
    /// It is over: its work is done, or somebody ended it.
    Ended,
}

/// What is told of the user's memory ([`Step::Memory`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryEvent {
    /// It is kept now, as the user asked.
    Kept,
    /// It was let go of, as the user asked.
    Forgot,
    /// The user is asked whether it is to be kept.
    Asks,
}

/// How a question about a policy ended ([`Step::PolicyAnswered`]), or one about the user's memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyWord {
    /// Nobody answered in time.
    NoAnswer,
    /// It was taken back: the user said something else, or what it was about is over.
    Withdrawn,
    #[serde(untagged)]
    Said(PolicyAnswer),
}

/// What became of a wait for something to show ([`Step::Watch`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatchEvent {
    /// It began.
    Waiting,
    /// The judge says that it shows.
    Yes,
    /// Not yet.
    No,
    /// It showed, but what was prepared could not be done at once, and now it is gone: the model
    /// that acts is asked.
    Missed,
    /// The judge cannot tell: the model that acts is asked.
    Unsure,
    /// The judge gave no answer: the model that acts is asked.
    Failed,
    /// It showed and what was prepared runs, or the model that acts is asked: the time is over,
    /// the judge could not tell, the displays changed. Or it is waited for no more: the model
    /// dropped it or wrote another in its place, its item of the list is closed, the user said
    /// something new. A pause ends none, and one that the task's end cuts short has no such step.
    Over,
}

/// Who a request is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestKind {
    /// The agent that acts.
    Act,
    /// An agent that watches and helps.
    Help,
    /// The writer of a policy, in the place of the agent that acts: it writes the first of it, or looks
    /// on while it acts and makes it better.
    Write,
    /// The same request, to the agent's backup model, because the reply was slow to begin.
    Backup,
    /// The check beside a request: is the task finished?
    Check,
    /// The question to the judge whether what the task waits for shows ([`Step::Watch`]).
    Watch,
    /// Made on the words heard so far, before the user let go of the talk key; it is shown once
    /// it is taken as the reply.
    Guess,
    /// The short request at a task's start: is this task simple? ([`crate::RouteConfig`])
    Route,
    /// What the user said to a paused task: do they want it to go on, and if not, what is there to
    /// answer?
    Answer,
}

/// Why the right to act moved from one agent to another ([`Step::Actor`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RightMoved {
    /// The agent that held it wrote `handover`.
    Handover,
    /// The agent's actions were refused, several in a row ([`crate::StuckConfig`]).
    Refused,
    /// Several of its replies in a row changed nothing on the screen.
    NoChange,
    /// Nothing it did changed the screen for a while, or whoever is asked about it
    /// ([`crate::StuckConfig::judge`]) says it is not getting on.
    NoProgress,
    /// It asked the user a question it had asked before.
    AskedAgain,
    /// It wrote `fail`.
    Failed,
    /// The agent that stood in for a stuck one moved the task on, or is needed no more: the right
    /// goes back.
    Progressed,
    /// The task was judged hard at its start ([`crate::RouteConfig`]).
    Hard,
}

/// Why a reply was read no further.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CutReason {
    /// A line started like a command and was not one.
    BadLine,
    /// The reply ran the most actions a reply may.
    Limit,
    /// One of its actions was not run.
    NotRun,
    /// The user said something new.
    UserSaid,
    /// The right to act was lost: the user took over or stopped.
    LostControl,
    /// The task ended. A reply that ends the task itself, or asks, is not cut: the end of its
    /// stream follows as for any reply.
    Ended,
    /// The screen changed a lot, and not by the agent's actions, while it was written.
    ScreenChanged,
    /// The backup model's reply began first.
    BackupWon,
    /// The agent's own model's reply began first.
    PrimaryWon,
    /// A check whose reply was over before it answered.
    TooLate,
}
