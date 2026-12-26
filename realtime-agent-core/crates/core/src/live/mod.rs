//! Live, as a team writes it: what the model that talks with the user is told, which tools it may
//! call, and what is done about what happens while they talk.
//!
//! The sound goes straight between the shell and the model, and no code of a team's is waited for
//! with it. All else that happens is told here ([`Happened`]): the user begins to speak, what they
//! said, a tool the model calls, a step of the task under way. What is to be done about it is said to
//! the session ([`Cx`]): the model says something, an action is carried out, a job goes to those
//! who do the tasks; or nothing. Code that says nothing leaves the model to itself.
//!
//! What holds for whatever is written here, as for all members ([`crate::member`]): an action goes
//! through the gate, on the frame the model was shown; once the user has stopped it or took over
//! nothing runs until they speak again; and what is asked of models spends from the one budget.
//!
//! [`Usual`] is the app's own, written with this and nothing else. One that changes a part of it
//! hands the rest on:
//!
//! ```
//! use ra_core::live::{Cx, Happened, Here, Live, Opening, Talks, Usual};
//!
//! /// Says nothing of a job's steps, and answers briefly.
//! struct Quiet;
//!
//! struct QuietTalks(Box<dyn Talks>);
//!
//! impl Live for Quiet {
//!     fn begins(&self) -> Box<dyn Talks> {
//!         Box::new(QuietTalks(Usual.begins()))
//!     }
//! }
//!
//! impl Talks for QuietTalks {
//!     fn opens(&mut self, here: &Here) -> Opening {
//!         let mut opening = self.0.opens(here);
//!         opening.instructions += "\nAnswer in ten words at most.";
//!         opening
//!     }
//!
//!     fn happens(&mut self, what: Happened, cx: &Cx) {
//!         if !matches!(what, Happened::Step { .. }) {
//!             self.0.happens(what, cx);
//!         }
//!     }
//! }
//! ```

pub(crate) mod usual;

use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ra_commands::Space;
use ra_model::{LiveTool, Observation};

use crate::progress::Progress;
use crate::round::Policy;

pub use usual::Usual;

/// How a team's Live works.
pub trait Live: Send + Sync {
    /// Live goes on: whoever talks with the user from here until it is off.
    fn begins(&self) -> Box<dyn Talks>;
}

/// Live, for one time that it is on.
pub trait Talks: Send {
    /// A session with the model is opened: when Live goes on, and again when the provider ends one and
    /// the talk goes on in another.
    fn opens(&mut self, here: &Here) -> Opening;

    /// Something happened. It returns at once: what takes longer is done elsewhere, with
    /// [`Cx::later`].
    fn happens(&mut self, what: Happened, cx: &Cx);
}

/// What there is for the model to be told when a session with it is opened.
#[derive(Debug, Clone, PartialEq)]
pub struct Here {
    /// The model's name in the session.
    pub name: String,
    /// What it is shown of the screen.
    pub observation: Observation,
    /// It may act itself, with the app's tool [`ACT`].
    pub acts: bool,
    /// Somebody else does the tasks: a job can be handed over, with [`HAND_OVER`].
    pub hands_over: bool,
    /// In so many calls it may act itself for one thing the user says, before the rest is a job for them
    /// ([`crate::LiveConfig::own_calls`]).
    pub own_calls: u32,
    /// It may give a policy that acts by itself, with [`POLICY`].
    pub policies: bool,
    /// The commands it may write, a line or more for each.
    pub commands: String,
    /// The words of those that only look and are its team's own ([`crate::look`]).
    pub looks: Vec<String>,
    /// The rules on saying what a command acts on.
    pub pointing: String,
    /// The rules that hold for the keys, and for this kind of computer.
    pub computer: String,
}

impl Here {
    /// The same for a model that has, of the app's tools, only those `has` says. The app's own Live
    /// ([`Usual`]) then tells it of no other, and one that has no [`ACT`] to hand over all there is to do.
    pub fn having(&self, has: impl Fn(&str) -> bool) -> Self {
        Self {
            acts: self.acts && has(ACT),
            hands_over: self.hands_over && has(HAND_OVER),
            policies: self.policies && has(POLICY),
            ..self.clone()
        }
    }
}

/// The app's tool that runs commands: `{"commands": ["click 10 20"]}`, three at most.
pub const ACT: &str = "act";
/// The one that hands a job to those who do the tasks, `{"job": "..."}`, passes on what the user adds
/// to it, or stops it, `{"stop": true}`.
pub const HAND_OVER: &str = "delegate";
/// The one that gives, changes or ends its policy.
pub const POLICY: &str = "policy";

/// How a session with the model begins.
///
/// To the instructions the session adds what is not a team's to leave out: what the user wrote
/// for this model, how a policy is written, their memory, the work it may be given, and how many
/// displays there are.
#[derive(Debug, Clone, PartialEq)]
pub struct Opening {
    pub instructions: String,
    /// What it may call: the app's own ([`Opening::tool`]), and others that the code answers.
    pub tools: Vec<LiveTool>,
    /// What stands above notes it is not to answer ([`Cx::note`]).
    pub note: String,
    /// What stands above words it is to say to the user ([`Cx::say`]).
    pub say: String,
}

impl Opening {
    /// The app's own tool of this name.
    pub fn tool(name: &str) -> Option<LiveTool> {
        usual::tool(name)
    }
}

/// What happens while Live is on.
#[derive(Debug, Clone, PartialEq)]
pub enum Happened {
    /// The user begins to speak. What the model was saying is not played any more.
    Speaks,
    /// The user is silent again.
    Silent,
    /// What the user says, as it is written down: a piece of it.
    Heard(String),
    /// Words typed for the user, which the model has already.
    Typed(String),
    /// The model has said this, and nobody spoke over it.
    Said(String),
    /// The model calls a tool, and waits for the answer: [`Cx::run`] gives that for the app's own, and
    /// [`Cx::answer`], [`Cx::act`] or [`Cx::hand_over`] for any.
    Called(Called),
    /// A step of the task under way, which others do.
    Step {
        progress: Box<Progress>,
        /// The model handed it over: it knows what the task is.
        handed_over: bool,
    },
    /// Something of its policy, which answers to nobody; `over`: it has ended.
    Policy { text: String, over: bool },
}

/// A tool call of the model's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Called {
    /// What the session knows it by.
    pub id: String,
    pub name: String,
    /// JSON, as the model wrote it.
    pub arguments: String,
}

/// What is asked of the session, done in the order it is asked.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Do {
    Turn(String),
    Note { text: String, at_once: bool },
    Say(String),
    Wake { text: String, over: bool },
    Run(Called),
    Answer { call: String, text: String },
    Act { call: String, commands: Vec<String> },
    HandOver { call: String, job: String },
    StopJob { call: String },
    Policy { call: String, policy: Policy },
    Hold(Option<Duration>),
    LetGo,
    Fail(String),
}

/// The session, for the code of a team's Live.
#[derive(Clone)]
pub struct Cx {
    asked: Arc<Mutex<VecDeque<Do>>>,
    /// Tells the session that something was asked, when it does not look by itself.
    wakes: Option<Arc<dyn Fn() + Send + Sync>>,
    tells: Arc<dyn Fn() + Send + Sync>,
    now: Now,
}

/// How things stand as something happens.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Now {
    /// Nothing keeps the model from acting: it may, none of its calls is open, the user does not
    /// speak and has not stopped it, and nobody else is at a task.
    pub free: bool,
    /// In how many of its calls it has acted since the user last said something, or since a task
    /// began. What was not carried out does not count, nor a look; nor does what it does for work it
    /// was given.
    pub acted: u32,
    /// How many of its calls that were to act came to nothing, one after the other: none of their
    /// commands ran, or nothing on the screen is different since. One that did not run because the user
    /// had stopped it or somebody else was at a task does not count.
    pub in_vain: u32,
    /// How it writes points on what it was shown last.
    pub space: Option<Space>,
}

impl fmt::Debug for Cx {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Cx")
    }
}

impl Cx {
    pub(crate) fn new(tells: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            asked: Arc::default(),
            wakes: None,
            tells: Arc::new(tells),
            now: Now::default(),
        }
    }

    pub(crate) fn at(&self, now: Now) -> Self {
        Self {
            now,
            ..self.clone()
        }
    }

    pub(crate) fn next(&self) -> Option<Do> {
        self.asked.lock().expect("no holder panics").pop_front()
    }

    fn asks(&self, what: Do) {
        let mut asked = self.asked.lock().expect("no holder panics");
        asked.push_back(what);
        drop(asked);
        if let Some(wakes) = &self.wakes {
            wakes();
        }
    }

    /// The same, for code that goes on elsewhere after [`Talks::happens`] has returned. What it asks
    /// once Live is off is not done.
    pub fn later(&self) -> Self {
        Self {
            wakes: Some(self.tells.clone()),
            ..self.clone()
        }
    }

    /// How things stood when it happened.
    pub fn now(&self) -> Now {
        self.now
    }

    // ---- what the model is told ----

    /// The model is told `text`, and answers it: aloud, or with a tool.
    pub fn turn(&self, text: impl Into<String>) {
        self.asks(Do::Turn(text.into()));
    }

    /// The model says `text` to the user, in its own words, as soon as neither of the two speaks.
    pub fn say(&self, text: impl Into<String>) {
        self.asks(Do::Say(text.into()));
    }

    /// The model is told `text` and does not answer. Notes wait, and go to it together every few
    /// seconds.
    pub fn note(&self, text: impl Into<String>) {
        let (text, at_once) = (text.into(), false);
        self.asks(Do::Note { text, at_once });
    }

    /// The same, as soon as neither of the two speaks.
    pub fn note_at_once(&self, text: impl Into<String>) {
        let (text, at_once) = (text.into(), true);
        self.asks(Do::Note { text, at_once });
    }

    /// The model is told `text` and may answer with a tool. What it says is not played, unless this
    /// is the `last` of its kind.
    pub fn wake(&self, text: impl Into<String>, last: bool) {
        let (text, over) = (text.into(), last);
        self.asks(Do::Wake { text, over });
    }

    // ---- a call of the model's ----

    /// Does what the call says, for one of the app's own tools, and answers it with what came of
    /// that.
    pub fn run(&self, call: Called) {
        self.asks(Do::Run(call));
    }

    /// Answers the call with `text`.
    pub fn answer(&self, call: &str, text: impl Into<String>) {
        let (call, text) = (call.into(), text.into());
        self.asks(Do::Answer { call, text });
    }

    /// Runs `commands`, three at most, as if the call had asked for them with [`ACT`]; it is answered
    /// with what became of each, and with the screen as they left it.
    pub fn act(&self, call: &str, commands: Vec<String>) {
        let call = call.into();
        self.asks(Do::Act { call, commands });
    }

    /// Hands `job` to those who do the tasks, or passes it on to them when they are at one; the call
    /// is answered with how that went. Of a call of [`ACT`] nothing is done then, and it is told so.
    pub fn hand_over(&self, call: &str, job: impl Into<String>) {
        let (call, job) = (call.into(), job.into());
        self.asks(Do::HandOver { call, job });
    }

    /// Stops the task under way, for this call.
    pub fn stop_job(&self, call: &str) {
        let call = call.into();
        self.asks(Do::StopJob { call });
    }

    /// Says what becomes of the model's policy, for this call.
    pub fn policy(&self, call: &str, policy: Policy) {
        let call = call.into();
        self.asks(Do::Policy { call, policy });
    }

    // ---- the task under way ----

    /// The next action of the task under way is held back: until [`Cx::let_go`], or, when it is said
    /// again with a time, until that has passed. For the words the user is saying may be about it.
    pub fn hold(&self, until: Option<Duration>) {
        self.asks(Do::Hold(until));
    }

    /// It goes on.
    pub fn let_go(&self) {
        self.asks(Do::LetGo);
    }

    /// The code failed: Live goes off, and the user reads `why`.
    pub fn fail(&self, why: impl Into<String>) {
        self.asks(Do::Fail(why.into()));
    }
}
