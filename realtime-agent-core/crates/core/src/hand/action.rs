//! What passes between the session and a [`super::Hand`].
//!
//! What a hand is shown is lent to it, so that one that leaves a step to the base costs no copy;
//! one that goes on with it later keeps it with `into_owned`. What a hand may not make or change
//! has no public constructor and no public field: the number of the work, the model's own
//! `confirm`, and the [`Permit`].

use std::borrow::Cow;

use bytes::Bytes;
use ra_protocol::{Action, Element, Epoch, FrameId, Point};
use tokio::time::Instant;

use crate::cx::{Refused, Work};
use crate::locate::{Confidence, Found, How};

/// An action a member wrote, before it is sent.
#[derive(Debug, Clone)]
pub struct Proposal<'a> {
    pub(crate) work: Work,
    pub(crate) who: Cow<'a, str>,
    /// Which line it is, of all the lines with an action.
    pub(crate) number: u64,
    pub(crate) line: Cow<'a, str>,
    pub(crate) action: Cow<'a, Action>,
    pub(crate) confirm: Option<Cow<'a, str>>,
    pub(crate) task: Cow<'a, str>,
    pub(crate) said: Cow<'a, [String]>,
    pub(crate) frame: FrameId,
    pub(crate) picture: Cow<'a, Bytes>,
}

impl Proposal<'_> {
    pub fn work(&self) -> Work {
        self.work
    }

    /// The member that wrote it, or the client outside the shell.
    pub fn who(&self) -> &str {
        &self.who
    }

    /// The line as its model wrote it.
    pub fn line(&self) -> &str {
        &self.line
    }

    /// What the line says. Where it lands is in its [`Place`].
    pub fn action(&self) -> &Action {
        &self.action
    }

    /// The question the user is asked before it: the model's own, or the one given here with
    /// [`Proposal::ask_first`].
    pub fn confirm(&self) -> Option<&str> {
        self.confirm.as_deref()
    }

    /// Has the user asked `question` before it, unless the model asks one of its own. There is no
    /// way to take a question back.
    pub fn ask_first(&mut self, question: impl Into<String>) {
        self.confirm
            .get_or_insert_with(|| Cow::Owned(question.into()));
    }

    /// What the user wants: the task, and what they said since.
    pub fn goal(&self) -> String {
        let words = std::iter::once(&*self.task).chain(self.said.iter().map(String::as_str));
        words.collect::<Vec<_>>().join("\n")
    }

    /// The newest frame when the step was asked for...
    pub fn frame(&self) -> FrameId {
        self.frame
    }

    /// ...and its picture.
    pub fn picture(&self) -> &Bytes {
        &self.picture
    }

    pub fn into_owned(self) -> Proposal<'static> {
        Proposal {
            work: self.work,
            who: Cow::Owned(self.who.into_owned()),
            number: self.number,
            line: Cow::Owned(self.line.into_owned()),
            action: Cow::Owned(self.action.into_owned()),
            confirm: self.confirm.map(|text| Cow::Owned(text.into_owned())),
            task: Cow::Owned(self.task.into_owned()),
            said: Cow::Owned(self.said.into_owned()),
            frame: self.frame,
            picture: Cow::Owned(self.picture.into_owned()),
        }
    }
}

/// Where an action lands, and how that was found out.
#[derive(Debug, Clone)]
pub struct Place<'a> {
    pub(crate) found: Option<Cow<'a, Found>>,
}

impl<'a> Place<'a> {
    /// A place on the picture of `frame` that no control of the window vouches for.
    pub fn at(point: Point, frame: FrameId) -> Self {
        let found = Found {
            at: point,
            how: How::Sight,
            confidence: Confidence::Medium,
            control: None,
            frame: Some(frame),
            number: None,
            pid: None,
        };
        Self {
            found: Some(Cow::Owned(found)),
        }
    }

    pub(crate) fn of(found: Option<&'a Found>) -> Self {
        Self {
            found: found.map(Cow::Borrowed),
        }
    }

    /// `None` for an action that points at nothing: text, keys, a wait.
    pub fn point(&self) -> Option<Point> {
        self.found.as_ref().map(|found| found.at)
    }

    /// The control it lands on, when one is known.
    pub fn control(&self) -> Option<&Element> {
        self.found.as_ref()?.control.as_ref()
    }

    /// How it was found, in a few words: "by its number in the list: button `Send`".
    pub fn words(&self) -> Option<String> {
        self.found.as_ref().map(|found| found.words())
    }

    pub fn into_owned(self) -> Place<'static> {
        Place {
            found: self.found.map(|found| Cow::Owned(found.into_owned())),
        }
    }
}

/// Whether an action goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    Go,
    /// Once the user has said yes to this question, or to the model's own when it asks one.
    Ask(String),
    /// Not at all, and why, for the model.
    No(String),
}

/// Leave for one member to send one action. The session alone makes one, for this action at this
/// place, on this frame, under this number of the work; it is good for one line of one reply, or
/// for one action that is no line of any, for a short time, and is gone once used. A stop, a
/// takeover, new words of the user's, the right to act going to another member and the end of the reply
/// void it.
#[derive(Debug)]
#[must_use]
pub struct Permit {
    pub(crate) work: Work,
    /// The member's place among the session's agents.
    pub(crate) agent: usize,
    pub(crate) epoch: Epoch,
    /// The reply, by its request, and the line; both 0 for an action of no reply.
    pub(crate) run: u64,
    pub(crate) number: u64,
    /// What the gate checks the target on.
    pub(crate) frame: FrameId,
    pub(crate) until: Instant,
    pub(crate) action: Action,
    pub(crate) found: Option<Found>,
}

impl Permit {
    /// It is no use from then on.
    pub fn until(&self) -> Instant {
        self.until
    }
}

/// An action on its way to the gate, or carried out.
#[derive(Debug, Clone)]
pub struct Sent<'a> {
    pub(crate) work: Work,
    pub(crate) id: Cow<'a, str>,
    pub(crate) line: Cow<'a, str>,
    pub(crate) action: Cow<'a, Action>,
    pub(crate) ran: Option<Ran<'a>>,
}

/// What there is to see of an action that ran.
#[derive(Debug, Clone)]
pub struct Ran<'a> {
    pub(crate) before: Option<Cow<'a, Bytes>>,
    pub(crate) after: Cow<'a, Bytes>,
    pub(crate) looks: Cow<'a, Effect>,
    pub(crate) beside: Vec<Cow<'a, str>>,
}

impl Sent<'_> {
    pub fn work(&self) -> Work {
        self.work
    }

    /// The action's number, as the records call it.
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn line(&self) -> &str {
        &self.line
    }

    /// As it was sent: at the place it was given.
    pub fn action(&self) -> &Action {
        &self.action
    }

    /// `None` until it ran: [`super::Hand::verify`] is given one that has.
    pub fn ran(&self) -> Option<&Ran<'_>> {
        self.ran.as_ref()
    }

    pub fn into_owned(self) -> Sent<'static> {
        Sent {
            work: self.work,
            id: Cow::Owned(self.id.into_owned()),
            line: Cow::Owned(self.line.into_owned()),
            action: Cow::Owned(self.action.into_owned()),
            ran: self.ran.map(|ran| Ran {
                before: ran.before.map(|jpeg| Cow::Owned(jpeg.into_owned())),
                after: Cow::Owned(ran.after.into_owned()),
                looks: Cow::Owned(ran.looks.into_owned()),
                beside: (ran.beside.into_iter())
                    .map(|line| Cow::Owned(line.into_owned()))
                    .collect(),
            }),
        }
    }
}

impl Ran<'_> {
    /// The last picture from before it, when that is still kept.
    pub fn before(&self) -> Option<&Bytes> {
        self.before.as_deref()
    }

    /// The newest picture since.
    pub fn after(&self) -> &Bytes {
        &self.after
    }

    /// What the base found different in the controls and the pictures: what is told when a hand says
    /// nothing else.
    pub fn looks(&self) -> &Effect {
        &self.looks
    }

    /// The lines of the other actions that ran since it did: a change may be their doing.
    pub fn beside(&self) -> &[Cow<'_, str>] {
        &self.beside
    }
}

pub use crate::session::Effect;

/// What came of an action the hand was to carry out.
pub type Outcome = Result<Sent<'static>, Refused>;
