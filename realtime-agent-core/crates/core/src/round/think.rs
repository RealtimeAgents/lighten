//! A round that a team thinks up itself, in place of the reply of a model ([`super::Round::think`]):
//! what it is given, and what it gives.

use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use futures_util::Stream;
use ra_model::Turn;
use ra_protocol::{Element, FrameId, Frontmost, Point};

use crate::cx::NoAnswer;
use crate::numbers::Numbered;

/// The steps of one round, as they come. The next is asked for once the one before went out, not
/// once its effect is known. Dropped, the round is cut short, and with it what it has asked.
pub type Steps = Pin<Box<dyn Stream<Item = Result<Given, NoAnswer>> + Send>>;

/// What a team gives.
#[derive(Debug, Clone, PartialEq)]
pub enum Given {
    Line(Line),
    /// The lines after it are meant for this frame, which it looked at in this round
    /// ([`crate::cx::Cx::look`], [`crate::cx::Cx::changed`]).
    Look(FrameId),
    /// A policy: a step that goes on ([`Policy`]).
    Policy(Policy),
}

/// What is done with the policy of whoever gives this: a step that goes on. It runs on every frame,
/// rounds or not, until its work is over or somebody ends it; whoever gave it looks on round by round
/// ([`Info::policy`]), and changes it, or ends it. While it runs it has the hand: a line that acts
/// ends it. A session has one: a second takes the place of the first.
///
/// What came of one of these is among [`Info::steps`] like any step, as `policy`, `patch`, `back 3`,
/// `take 2` or `stop policy WHY`, but for `GoOn`. One that cannot be read, or fails when it is tried, did not
/// run, the text says why, and the policy there was goes on as it was. A round that gives none of
/// them while the policy runs lets it go on too, unless it was held: that goes on with a `GoOn` or a
/// change.
#[derive(Debug, Clone, PartialEq)]
pub enum Policy {
    /// JavaScript, all of it. The first begins; a later one is another revision, and the state stays.
    Whole(String),
    /// The functions of it that are written anew.
    Patch(String),
    /// The policy as it was at this revision.
    Back(u64),
    /// One of those of earlier times, by its number, from 1, in the list that whoever gives this was
    /// told last ([`crate::cx::Cx::kept_policies`]): it goes in whole.
    Take(u64),
    GoOn,
    /// It is over, and why.
    Stop(String),
}

/// A line of the command language.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Line {
    /// Its points are in pixels of the screen it is meant for, unless `by` says otherwise.
    pub text: String,
    /// Put to the user first.
    pub ask: Option<String>,
    /// The model whose way of writing points it has.
    pub by: Option<String>,
    /// It is done though the place it is for has changed.
    pub anyway: bool,
    /// When it is not done, the rest of this round still is.
    pub go_on: bool,
}

impl From<&str> for Line {
    fn from(text: &str) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }
}

/// What there is to know in a round: plain facts, each its own.
#[derive(Debug, Clone, PartialEq)]
pub struct Info {
    /// The number of the task: another one, and nothing of the last holds any more.
    pub task: u64,
    /// What it is to do: the task in the user's words, or the part of it that it was given.
    pub goal: String,
    /// What the user said since the task began.
    pub said: Vec<String>,
    /// The screen when the user began to say what the task is, or their last words.
    pub began: Option<Began>,
    pub screen: Screen,
    /// Every step so far, the oldest first.
    pub steps: Vec<Stepped>,
    /// What was noted in this task (`remember`).
    pub notes: Vec<String>,
    /// What others and the session told it in this task, the oldest first: a watcher's advice, new
    /// instructions from whoever gave it its work, that the task was paused.
    pub heard: Vec<String>,
    /// The tasks before this one, the oldest first.
    pub earlier: Vec<Earlier>,
    /// The user's memory, all of it that is on, in the order it was kept.
    pub memories: Vec<crate::memory::Known>,
    /// The task goes on until its goal is reached.
    pub persistent: bool,
    /// The policy it gave ([`Given::Policy`]), and what that did since its last round. In the round
    /// after its end it is there once more, with [`Running::ended`].
    pub policy: Option<Running>,
}

/// A policy under way: plain facts, each its own.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Running {
    /// Its number: each policy and each change of it has the next one.
    pub revision: u64,
    /// When its engine started, on the clock of `rounds`: a policy's own time (`env.now()`) counts from
    /// there.
    pub started_us: ra_protocol::Micros,
    /// The first revision with this very source, by which its rounds are counted: one gone back to
    /// is no other.
    pub same_as: u64,
    pub source: String,
    /// What its last tick kept.
    pub state: serde_json::Value,
    /// Nothing of it is done until whoever gave it says that it goes on: the task was paused, or the
    /// user said something new.
    pub held: bool,
    /// Its actions since the last round, the oldest first.
    pub did: Vec<Acted>,
    /// What it said since then.
    pub said: Vec<Said>,
    /// How well it does by its own measure, more is better.
    pub score: Option<f64>,
    /// How each revision that had a score did, the oldest first.
    pub tried: Vec<Tried>,
    /// The rounds of a task played again and again that are over, the oldest first. Those that ended
    /// since the last look have their last seconds with them ([`crate::policies::ends`]).
    pub rounds: Vec<ra_policy::Round>,
    /// What each revision that played one is worth, by all of them together, and how sure it is that it
    /// is worth more than the one that is in: by its first number, as [`ra_policy::Round::by`].
    pub worth: std::collections::BTreeMap<u64, ra_policy::Worth>,
    /// From the frame an action was decided on to its reaching the app, in ms: the median, and what
    /// one in ten goes over.
    pub lag_ms: Option<(u64, u64)>,
    /// How its ticks went since the last look: how many, how long they took, how many came to nothing.
    pub ticks: Option<ra_policy::Ticks>,
    /// Its ticks come to nothing.
    pub failing: Option<Failing>,
    /// What cannot be taken back that it did or began, in words.
    pub transactions: String,
    /// What its last look at the screen read, in words.
    pub facts: String,
    /// How long it has run.
    pub ran: Duration,
    /// It is over, and why.
    pub ended: Option<String>,
}

/// How a revision of a policy did.
#[derive(Debug, Clone, PartialEq)]
pub struct Tried {
    pub revision: u64,
    /// The score when it went in, and the highest while it ran.
    pub began: f64,
    pub best: f64,
    pub ran: Duration,
}

/// An action of a policy.
#[derive(Debug, Clone, PartialEq)]
pub struct Acted {
    /// With the name the policy gave it: `steer: press left`.
    pub line: String,
    /// `applied`, or what else became of it: `rejected`, `cancelled`, `not sent`...
    pub status: String,
    pub reason: Option<String>,
    /// How often: one that it asked for on every frame, and that was not sent, is one with a count.
    pub times: u32,
    /// When something was heard of it last, since the task began.
    pub at: Duration,
}

/// Words of a policy for whoever looks on.
#[derive(Debug, Clone, PartialEq)]
pub struct Said {
    pub text: String,
    /// How often it said the same.
    pub times: u32,
    /// When it did first, since the task began.
    pub at: Duration,
    /// The frame it had before it then, and the part of it that it read
    /// ([`crate::policies::pictured`]).
    pub saw: Option<ra_policy::Saw>,
}

/// A policy whose ticks come to nothing: they throw, run too long or return nonsense.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failing {
    pub why: String,
    pub times: u32,
    /// Since the task began.
    pub since: Duration,
}

impl Running {
    /// A moment on the clock of `rounds` in the policy's own time, in seconds.
    pub fn at_s(&self, us: ra_protocol::Micros) -> f64 {
        us.saturating_sub(self.started_us) as f64 / 1e6
    }
}

/// A policy of an earlier time, whole ([`crate::cx::Cx::kept_policies`]).
#[derive(Debug, Clone, PartialEq)]
pub struct KeptPolicy {
    /// What it was asked for.
    pub wanted: String,
    /// The best it did, by its own measure, and how long it ran.
    pub score: Option<f64>,
    pub ran: Duration,
    /// The model that wrote it, and the day.
    pub by: String,
    pub source: String,
}

/// A function that policies may call as `tools.NAME(...)` ([`crate::cx::Cx::tools`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tool {
    pub name: String,
    /// How it is called, what it answers and what it costs.
    pub about: String,
    /// `shipped`, or the model that wrote it, the day and the task.
    pub by: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub frame: FrameId,
    /// A JPEG.
    pub picture: Bytes,
    /// Its width and height in pixels: points on it are in these.
    pub size: [u32; 2],
    /// The controls of the window in front, in the frame's pixels.
    pub controls: Arc<[Numbered]>,
    pub window: Option<Frontmost>,
    pub pointer: Option<Point>,
    /// The controls as our own agent is told them.
    pub text: Arc<str>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Began {
    /// A JPEG.
    pub picture: Bytes,
    pub pointer: Option<Point>,
    /// The control under the pointer.
    pub control: Option<Element>,
}

/// A step, and what came of it as far as it is known.
#[derive(Debug, Clone, PartialEq)]
pub struct Stepped {
    /// The number of the round it was given in, from 1.
    pub round: u32,
    /// Its points are in pixels of the screen it was meant for.
    pub line: String,
    /// It was carried out.
    pub ran: bool,
    /// Whether the screen showed something of it; none while that is not known, and for a step that
    /// shows nothing.
    pub changed: Option<bool>,
    /// What came of it, or why it was not carried out.
    pub text: String,
    /// Since the task began.
    pub at: Duration,
}

/// A task before this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Earlier {
    /// What the user said in it.
    pub said: String,
    /// How it ended.
    pub outcome: String,
    /// What it did last, the oldest first: commands as they were written, points in pixels.
    pub steps: Vec<String>,
}

/// An older screen ([`crate::cx::Cx::screens`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Past {
    /// Since the task began.
    pub at: Duration,
    pub frame: FrameId,
    /// A JPEG.
    pub picture: Bytes,
}

/// What a line says, as the session reads it ([`crate::cx::Cx::means`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Means {
    /// What the action is, as the protocol names it: `click`, `drag`, `type`...
    pub kind: String,
    /// Where it lands, in pixels of the screen the line is meant for.
    pub point: Option<Point>,
    /// The control there, or the one it names: its number and its name.
    pub control: Option<(u32, Option<String>)>,
}

/// Facts in the place of those there are, for [`crate::cx::Cx::asked_as`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Changed {
    pub goal: Option<String>,
    pub said: Option<Vec<String>>,
    pub notes: Option<Vec<String>>,
    /// The numbers of what is told of the user's memory.
    pub memories: Option<Vec<u64>>,
    /// All of these are told whole: [`AskedAs::older`] is empty then.
    pub steps: Option<Vec<Stepped>>,
    /// How many of its newest replies are told whole; none is as [`crate::Config::history_replies`]
    /// says. Its replies are the rounds before this one that gave a command.
    pub whole: Option<usize>,
}

/// What our own agent would be asked now, in pieces ([`crate::cx::Cx::asked_as`]).
///
/// They come to its request so: `past`, a turn of the user's with `notes`, `before` and `now`;
/// neighbours of one role are one turn, and texts beside each other one text; `task` begins the first
/// text of the user's, and `older` follows it.
#[derive(Debug, Clone, PartialEq)]
pub struct AskedAs {
    pub system: String,
    /// What it is to do: the task and what was said to it before this round, with the tasks before.
    /// In none of the turns.
    pub task: String,
    /// A line for each of its replies before those in `past`, the oldest first, under a heading of
    /// theirs. Empty when there is none that did something.
    pub older: String,
    /// Its last replies and what it was told with each, the oldest first; the last turn, if there is
    /// anything to say, is what came of its last one and what is new.
    pub past: Vec<Turn>,
    /// What was noted in the task.
    pub notes: String,
    /// The app that was in front before, as it was when it was left ([`crate::Config::app_before`]):
    /// words, and its last picture. None where there was no other, and for a model that takes no
    /// pictures.
    pub before: Option<Turn>,
    /// The screen.
    pub now: Turn,
    /// The most it may write.
    pub max_output_tokens: u32,
}
