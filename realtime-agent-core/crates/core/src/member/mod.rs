//! Members and teams: whoever can be given work and brings it to an end.
//!
//! An agent of the configuration is a member: its model looks, thinks and acts, round after
//! round, as it does when it works alone. The Live agent is one too: its session is told of the
//! work and goes on by itself until it says how that stands ([`crate::hand::LiveParts`]); what the
//! user says to it aloud is no work and stays with it. A team is a member written in code: it gives
//! its work to other members, by their names, and says when it is done. So is a command-line agent
//! of the configuration ([`crate::Config::cli_agents`]) a member: it never has the right to act, the user is
//! shown the whole of what it is given and says yes first, and its last words are what came of the
//! work, each line marked when they are more than one, for it may have read them anywhere. What takes
//! the user's task is one member too, the outermost ([`crate::hand::Parts::outermost`]); without one
//! the session goes on as it does without teams.
//!
//! A team in full, for a driver whom a coach helps out:
//!
//! ```
//! use ra_core::member::{Cx, Done, Goal, Member};
//!
//! struct Coach {
//!     driver: String,
//!     coach: String,
//!     /// The model that is asked.
//!     eyes: String,
//! }
//!
//! impl Member for Coach {
//!     fn members(&self) -> Vec<String> {
//!         vec![self.driver.clone(), self.coach.clone()]
//!     }
//!
//!     async fn run(&self, cx: &Cx, goal: Goal) -> Done {
//!         let job = cx.work(&self.driver, goal);
//!         let mut changes = cx.changes();
//!         loop {
//!             tokio::select! {
//!                 done = job.done() => return done,
//!                 screen = changes.next() => {
//!                     let near = cx.ask(&self.eyes, &screen, "Is something about to go wrong?");
//!                     if near.await.is_ok_and(|answer| answer.is_for()) {
//!                         cx.work(&self.coach, "Avoid what is about to go wrong").await;
//!                     }
//!                 }
//!             }
//!         }
//!     }
//! }
//! ```
//!
//! What holds for every team, whatever its code does:
//!
//! 1. Work belongs to the work it was given for: once that is over, or stopped, so is all that it
//!    gave out.
//! 2. One member at a time has the right to act. When it goes to another, what the one before had ready
//!    is not carried out any more, and the keys it held down are let go. After [`Cx::work`] it
//!    goes back by itself.
//! 3. New instructions ([`Job::instruct`]) void what was ready under the old ones. Only the user's
//!    words undo a stop.
//! 4. The user's own words go down with the work to the last member ([`Goal::user`]).
//! 5. While the task is paused, or a model waits for the user's answer to its `ask`, all work
//!    stands where it is, the code of a team too. When a persistent task counts as finished is
//!    asked of the outermost work alone.
//! 6. All spend from one budget, and the most a question or a member's request can cost is set
//!    aside before it is asked.
//! 7. No member is part of itself: a session with such a team does not start, and says which.
//!
//! The code of a team runs in a task of its own and is asked nothing between two actions. It
//! may wait for whatever it likes: the session goes on.

mod asked;
mod cx;
mod inside;
mod job;
pub mod ours;

use ra_words::Wording;
use std::any::Any;
use std::collections::BTreeMap;
use std::fmt;
use std::pin::Pin;
use std::sync::Arc;

use crate::ability::AskConfig;

pub use asked::{Query, Whom};
pub(crate) use cx::{Because, Order, Ordered, Shared, With};
pub use cx::{Cx, Hears, Hold, Screen, Screens, Task};
pub(crate) use inside::{Inside, join};
pub(crate) use job::Told;
pub use job::{Did, Event, Events, Job};

/// Takes work and brings it to an end.
pub trait Member: Send + Sync {
    /// The members it gives work to, by their names: agents or command-line agents of the
    /// configuration, or others written in code. Read once, when the session starts, which it does
    /// not when one of them is not there or has this member among its own. Work given to one that is
    /// not named here is refused.
    fn members(&self) -> Vec<String> {
        Vec::new()
    }

    /// Whom it asks by [`Whom::Asked`]. Read once too: a session that has not all of their models
    /// does not start.
    fn asks(&self) -> Vec<AskConfig> {
        Vec::new()
    }

    /// The session's models it asks in words, such as with [`Cx::write`]. Read once too, for the
    /// same.
    fn models(&self) -> Vec<String> {
        Vec::new()
    }

    /// Does the work, and returns when it is over. It is dropped where it waits when the work is
    /// stopped, and with it all it gave out. Written as `async fn run(&self, cx: &Cx, goal: Goal)
    /// -> Done`.
    fn run(&self, cx: &Cx, goal: Goal) -> impl Future<Output = Done> + Send;

    /// The member that gets the task as the user said it, and at once, when this one does: what its
    /// model is asked can then be on its way while they still speak
    /// ([`crate::Config::speculate`]).
    fn begins(&self) -> Option<String> {
        None
    }

    /// Whether those it names know of each other: each is told who the others are, and may write
    /// them a note or say who is to go on in its place ([`Did::HandsOver`]).
    fn acquainted(&self) -> bool {
        false
    }

    /// Words that come while it works: the user's, or of the member that gave it the work. It
    /// returns at once; never while [`Member::run`] is being driven, so that what both use needs
    /// no more than a lock nobody waits for. Left alone, they go on to those who work for it. The
    /// user's words are in the next request of every model at work, whatever is done here.
    fn told(&self, cx: &Cx, words: Words) {
        cx.pass_on(words);
    }
}

/// A member of whatever class.
#[derive(Clone)]
pub struct AnyMember {
    member: Arc<dyn Boxed>,
    /// Its names, when its team does a part of the work in another.
    inside: Option<Arc<Inside>>,
}

impl<M: Member + 'static> From<M> for AnyMember {
    fn from(member: M) -> Self {
        Self {
            member: Arc::new(member),
            inside: None,
        }
    }
}

/// Two of this crate's own ([`ours`]) are the same when they do the same, and any other only
/// itself.
impl PartialEq for AnyMember {
    fn eq(&self, other: &Self) -> bool {
        let same = Arc::ptr_eq(&self.member, &other.member)
            || ours::same(self.member.any(), other.member.any());
        same && self.inside == other.inside
    }
}

impl fmt::Debug for AnyMember {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "a member for {:?}", self.members())
    }
}

/// Members written in code, by their names, and the one of them that takes the user's tasks.
#[derive(Debug, Clone, PartialEq)]
pub struct Team {
    pub members: BTreeMap<String, AnyMember>,
    pub outermost: String,
}

impl Team {
    /// Of one member.
    pub fn new(name: impl Into<String>, member: impl Into<AnyMember>) -> Self {
        let outermost = name.into();
        Self {
            members: BTreeMap::from([(outermost.clone(), member.into())]),
            outermost,
        }
    }

    /// With `member` around it: that takes the tasks now, and gives work to the one that did.
    pub fn within(mut self, name: impl Into<String>, member: impl Into<AnyMember>) -> Self {
        self.outermost = name.into();
        self.members.insert(self.outermost.clone(), member.into());
        self
    }

    /// Whom its members ask ([`Member::asks`]).
    pub fn asks(&self) -> Vec<AskConfig> {
        self.members.values().flat_map(AnyMember::asks).collect()
    }

    /// The models its members ask in words ([`Member::models`]).
    pub fn models(&self) -> Vec<String> {
        self.members.values().flat_map(AnyMember::models).collect()
    }

    /// Those of its members that are a `T`.
    pub fn all<T: Member + 'static>(&self) -> impl Iterator<Item = &T> {
        self.members.values().filter_map(AnyMember::get)
    }
}

/// What [`Member`] is without its class.
trait Boxed: Send + Sync {
    fn any(&self) -> &dyn Any;
    fn members(&self) -> Vec<String>;
    fn asks(&self) -> Vec<AskConfig>;
    fn models(&self) -> Vec<String>;
    fn begins(&self) -> Option<String>;
    fn acquainted(&self) -> bool;
    fn run<'a>(&'a self, cx: &'a Cx, goal: Goal)
    -> Pin<Box<dyn Future<Output = Done> + Send + 'a>>;
    fn told(&self, cx: &Cx, words: Words);
}

impl<M: Member + 'static> Boxed for M {
    fn any(&self) -> &dyn Any {
        self
    }

    fn members(&self) -> Vec<String> {
        Member::members(self)
    }

    fn asks(&self) -> Vec<AskConfig> {
        Member::asks(self)
    }

    fn models(&self) -> Vec<String> {
        Member::models(self)
    }

    fn begins(&self) -> Option<String> {
        Member::begins(self)
    }

    fn acquainted(&self) -> bool {
        Member::acquainted(self)
    }

    fn run<'a>(
        &'a self,
        cx: &'a Cx,
        goal: Goal,
    ) -> Pin<Box<dyn Future<Output = Done> + Send + 'a>> {
        Box::pin(Member::run(self, cx, goal))
    }

    fn told(&self, cx: &Cx, words: Words) {
        Member::told(self, cx, words);
    }
}

impl AnyMember {
    /// It as what it is, when it is a `T`.
    pub fn get<T: Member + 'static>(&self) -> Option<&T> {
        self.member.any().downcast_ref()
    }

    /// One of the team that these are the names of.
    pub(crate) fn inside(self, inside: &Arc<Inside>) -> Self {
        Self {
            inside: Some(inside.clone()),
            ..self
        }
    }

    /// With its team in the place `place` of another one.
    pub(crate) fn deeper(self, place: &str) -> Self {
        let inside = self.inside.map(|inside| Arc::new(inside.deeper(place)));
        Self { inside, ..self }
    }

    pub(crate) fn names(&self) -> Option<&Arc<Inside>> {
        self.inside.as_ref()
    }

    /// What the session calls whom it calls `name`.
    fn known(&self, name: String) -> String {
        match &self.inside {
            Some(inside) => inside.outside(&name),
            None => name,
        }
    }

    pub(crate) fn members(&self) -> Vec<String> {
        let members = self.member.members().into_iter();
        members.map(|name| self.known(name)).collect()
    }

    /// Whom it asks ([`Member::asks`]).
    pub fn asks(&self) -> Vec<AskConfig> {
        self.member.asks()
    }

    /// The models it asks in words ([`Member::models`]).
    pub fn models(&self) -> Vec<String> {
        self.member.models()
    }

    pub(crate) fn begins(&self) -> Option<String> {
        self.member.begins().map(|name| self.known(name))
    }

    pub(crate) fn acquainted(&self) -> bool {
        self.member.acquainted()
    }

    pub(crate) async fn run(&self, cx: &Cx, goal: Goal) -> Done {
        self.member.run(cx, goal).await
    }

    pub(crate) fn told(&self, cx: &Cx, words: Words) {
        self.member.told(cx, words);
    }
}

/// What a member is to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Goal {
    /// In the words of whoever gives the work: the user's own for the outermost member.
    pub what: String,
    pub(crate) user: Vec<String>,
    pub(crate) note: Option<String>,
    pub(crate) ways: Ways,
}

/// What a [`Goal`] says of the work beside what it is. It holds for the one that is given it, not
/// for those that one gives work to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Ways {
    pub(crate) kept_at: bool,
    pub(crate) relieved: bool,
    pub(crate) checked: bool,
}

impl Goal {
    pub fn new(what: impl Into<String>) -> Self {
        Self {
            what: what.into(),
            user: Vec::new(),
            note: None,
            ways: Ways::default(),
        }
    }

    /// The same, and whoever gets it is told `note` with it, once and in these words: why
    /// it is given the work again, say.
    pub fn told(&self, note: impl Into<String>) -> Self {
        Self {
            note: Some(note.into()),
            ..self.clone()
        }
    }

    /// The same, for one that gets the user's task itself, and whose `done` is the end of it: it
    /// does what an agent that works alone does. In a persistent task its work ends neither with
    /// a `fail` nor when its model does not answer, and with a `done` only when nothing is left on
    /// the task's list. It says nothing about a part of the task, nor below a member that was
    /// not given its own work so.
    pub fn kept_at(&self) -> Self {
        let mut goal = self.clone();
        goal.ways.kept_at = true;
        goal
    }

    /// The same, and whoever gives it has another who can go on in its place: one that is kept at
    /// its work and sees no way on says so earlier ([`Did::Stalled`]).
    pub fn relieved(&self) -> Self {
        let mut goal = self.clone();
        goal.ways.relieved = true;
        goal
    }

    /// The same, and whoever gives it looks whether it is done: nobody else is asked that.
    pub fn checked(&self) -> Self {
        let mut goal = self.clone();
        goal.ways.checked = true;
        goal
    }

    /// The user's own words, as they were when the work was given: the task, and what they said
    /// since. The session puts them in, whoever wrote the rest.
    pub fn user(&self) -> &[String] {
        &self.user
    }
}

impl From<&str> for Goal {
    fn from(what: &str) -> Self {
        Self::new(what)
    }
}

impl From<String> for Goal {
    fn from(what: String) -> Self {
        Self::new(what)
    }
}

impl From<&Goal> for Goal {
    fn from(goal: &Goal) -> Self {
        goal.clone()
    }
}

/// Words that come to a member at work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Words {
    pub text: String,
    pub(crate) by: By,
    pub(crate) instructs: bool,
}

/// Whose words they are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum By {
    User,
    /// The member of this name. Its words agree to no payment and let no paused task go on.
    Member(String),
}

impl Words {
    pub fn by(&self) -> &By {
        &self.by
    }

    /// Whether they change what is to be done, rather than add to what is known: what was ready
    /// under the old instructions is void already. So it is with all the user says.
    pub fn instructs(&self) -> bool {
        self.instructs
    }
}

/// What came of some work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    /// It is done; otherwise it failed, was stopped or was never begun.
    pub ok: bool,
    /// What came of it, or why it is not done.
    pub text: Wording,
}

impl Done {
    pub fn yes(text: impl Into<Wording>) -> Self {
        Self {
            ok: true,
            text: text.into(),
        }
    }

    pub fn no(why: impl Into<Wording>) -> Self {
        Self {
            ok: false,
            text: why.into(),
        }
    }
}
