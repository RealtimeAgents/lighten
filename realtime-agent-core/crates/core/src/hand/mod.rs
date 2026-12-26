//! The hand: the one way from an action a member wrote to the mouse and the keyboard.
//!
//! It finds where the action lands (`find`), and carries it out (`act`), with `check` before and
//! `verify` after. Each step is the base's unless a [`Hand`] rewrites it, and inside a rewritten
//! step the base's own work is there to call ([`Cx::base_check`] and the like). The base's `act`
//! always asks the hand's `check`, and the hand's `verify` judges what it sent: rewriting `check`
//! alone is enough to be asked before every action.
//!
//! The members of a session share one hand, and one that needs another has its own ([`Parts`]).
//! What none can get around is not here but in the session and the gate: an action goes only with
//! a [`Permit`], the question a model wants put to the user stays with its action, and a stop
//! ends every step under way (`session/members/replaced.rs`, `session/action/act.rs`). The agents of the
//! configuration act by it, all steps of it, the Live agent too. Policies, instant commands and
//! clients outside the shell go by it too, each without some of the steps, which one table names
//! (`session/action/alone.rs`).

mod action;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

pub(crate) use action::Ran;
pub use action::{Check, Effect, Outcome, Permit, Place, Proposal, Sent};

use crate::cx::{Cx, Refused, Step};
use crate::live::Live;
use crate::look::Look;
use crate::member::AnyMember;
use crate::round::Round;

/// The steps of an action, each done by the base unless it is rewritten. Its state is in its own
/// fields; `self` is an [`Arc`], so that a step answered later can keep it.
pub trait Hand: Send + Sync {
    /// What records call it.
    fn name(&self) -> &str;

    /// Read once, when the session starts.
    fn limits(&self) -> HandLimits {
        HandLimits::default()
    }

    /// Where the action lands. The base goes by the number or the name the member gave, the
    /// controls of the window, and a pointing model when one is configured. Asked before the
    /// right to act is needed.
    fn find(self: Arc<Self>, _cx: &Cx, _a: &Proposal<'_>) -> Step<Result<Place<'static>, Refused>> {
        Step::Base
    }

    /// Carries the action out, once the member holds the right to act and the place is in view.
    /// The base: `check`, then the permit, then to the gate, and on to the next line; what is
    /// different after it is looked up meanwhile. Nothing is done a second time by itself.
    ///
    /// Like `find`, for what members write and not for policies, instant commands or clients
    /// outside the shell.
    fn act(self: Arc<Self>, _cx: &Cx, _a: &Proposal<'_>, _at: &Place<'_>) -> Step<Outcome> {
        Step::Base
    }

    /// Whether the action goes. The base asks the reviewers the team is configured with, if any.
    /// The member's own `confirm` stands whatever this says. Asked about the actions of a client
    /// outside the shell too ([`Proposal::who`] is its name then), and not about a policy's or an
    /// instant command's.
    fn check(self: Arc<Self>, _cx: &Cx, _a: &Proposal<'_>, _at: &Place<'_>) -> Step<Check> {
        Step::Base
    }

    /// What is different after an action that ran, asked once the base has looked it up in the
    /// controls and the pictures ([`Sent::ran`]). The base: that. What this says is told in its
    /// place, so a hand that knows what the action was for can say whether it came. Not asked about
    /// an action the screen has nothing to show of, such as a wait.
    fn verify(self: Arc<Self>, _cx: &Cx, _sent: &Sent<'_>) -> Step<Effect> {
        Step::Base
    }

    /// Whether the rest of the reply waits until it is known what is different after this action,
    /// and is dropped when nothing is. The base goes on to the next line as soon as the gate has it.
    fn wait_for_effect(&self, _a: &Proposal<'_>) -> bool {
        false
    }
}

/// How long a step may take, and what then holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandLimits {
    /// Then the action is not sent, and the member looks again.
    pub find: Duration,
    /// The same, unless it was sent by then.
    pub act: Duration,
    /// Then the user is asked before the action.
    pub check: Duration,
    /// Then what the base found stands.
    pub verify: Duration,
    /// How long a [`Permit`] is good for.
    pub permit: Duration,
}

impl Default for HandLimits {
    fn default() -> Self {
        Self {
            find: Duration::from_secs(10),
            act: Duration::from_secs(30),
            check: Duration::from_secs(10),
            verify: Duration::from_secs(10),
            permit: Duration::from_secs(5),
        }
    }
}

/// What a session's members work with in place of the base's: nothing, by default, and then no
/// step is so much as asked for.
#[derive(Clone, Default)]
pub struct Parts {
    /// The hand they share.
    pub hand: Option<Arc<dyn Hand>>,
    /// What an agent of the configuration has of its own, by its name.
    pub members: HashMap<String, MemberParts>,
    /// The members written in code, by the names they are given work by ([`crate::member`]).
    pub written: HashMap<String, AnyMember>,
    /// The one of [`Parts::written`] that takes the user's tasks. Without one the agents do, as the
    /// configuration says.
    pub outermost: Option<String>,
    /// How Live works for the team ([`crate::live`]). Without one it is the app's own.
    pub live: Option<Arc<dyn Live>>,
    /// Ways to look that all its models have beside the app's own ([`crate::look`]).
    pub looks: Vec<Arc<dyn Look>>,
}

impl Parts {
    /// With `member` as another one written in code.
    pub fn with(mut self, name: impl Into<String>, member: impl Into<AnyMember>) -> Self {
        self.written.insert(name.into(), member.into());
        self
    }

    /// With this Live.
    pub fn talks(mut self, live: impl Live + 'static) -> Self {
        self.live = Some(Arc::new(live));
        self
    }

    /// With this way to look too.
    pub fn looks(mut self, look: impl Look + 'static) -> Self {
        self.looks.push(Arc::new(look));
        self
    }

    /// With the member of this name for the user's tasks.
    pub fn outermost(mut self, name: impl Into<String>) -> Self {
        self.outermost = Some(name.into());
        self
    }
}

/// What a member has of its own.
#[derive(Clone, Default)]
pub struct MemberParts {
    /// Without one it acts by the hand all share.
    pub hand: Option<Arc<dyn Hand>>,
    pub round: Option<Arc<dyn Round>>,
    /// For the Live agent.
    pub live: LiveParts,
}

/// What the Live agent ([`crate::LiveConfig`]) goes by as a member of a team.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LiveParts {
    /// The member it gives work to, with its tool `delegate`, for the work it has itself. Without
    /// one it does all of that work itself.
    pub behind: Option<String>,
    /// New instructions of another member's go into the session that is open. Left false, its
    /// session is opened anew for them where the old one left off, so that a call the model
    /// decided on under the old ones, and that is still on its way, never comes. In the open one
    /// such a call is told by the reply it is of, and by coming too soon after the new words to be
    /// an answer to them. The user's own words never open it anew.
    pub stays_open: bool,
}
