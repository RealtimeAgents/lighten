//! Work that was given to a member, for the one that gave it.

use std::future::IntoFuture;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ra_words::Wording;
use tokio::sync::{broadcast, watch};

use super::cx::{Order, Shared};
use super::{By, Done, Inside, Words};
#[cfg(doc)]
use super::{Goal, Member};
use crate::cx::BoxFuture;
use crate::progress::RightMoved;

/// How many of a job's events are kept for one that does not read them; the oldest go first.
const EVENTS_KEPT: usize = 256;

/// Work given to a member with [`super::Cx::work`] or [`super::Cx::start`]. It goes on when this
/// is dropped, and ends at the latest with the work it was given for.
///
/// `job.await` is its end, as [`Job::done`] is.
pub struct Job {
    pub(super) id: u64,
    /// The work it was given for, and by whom.
    pub(super) of: u64,
    pub(super) by: String,
    pub(super) who: String,
    /// The names of the code that has this, where they are not the session's.
    pub(super) inside: Option<Arc<Inside>>,
    pub(super) told: Arc<Told>,
    pub(super) shared: Arc<Shared>,
}

/// What the session tells of a job.
pub(crate) struct Told {
    done: watch::Sender<Option<Done>>,
    events: broadcast::Sender<Event>,
    /// Holds what happened before anybody asked.
    first: Mutex<Option<broadcast::Receiver<Event>>>,
}

impl Told {
    pub(crate) fn new() -> Self {
        let (events, first) = broadcast::channel(EVENTS_KEPT);
        Self {
            done: watch::Sender::new(None),
            events,
            first: Mutex::new(Some(first)),
        }
    }

    /// The job is over: nothing is told of it after this.
    pub(crate) fn over(&self, done: Done) {
        self.done.send_replace(Some(done));
    }

    /// What came of it, once it is over.
    pub(crate) fn came(&self) -> Option<Done> {
        self.done.borrow().clone()
    }

    pub(crate) fn event(&self, event: Event) {
        // Nobody may read them.
        let _ = self.events.send(event);
    }
}

/// Something a job's member did, or one that works for it.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    /// The member that did it.
    pub who: String,
    pub did: Did,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Did {
    /// Its model wrote an action that went to the gate, on this line.
    Sent(String),
    /// A reply its model wrote with the right to act is over, what it set off is known, and the screen is
    /// at rest after it. Its model is asked again only once this was read.
    Round {
        /// Each command with what became of it, in words.
        lines: Vec<String>,
        /// How many of its actions ran.
        ran: u32,
        /// How many were not run since the last that did, for a reason that lies in the action: its
        /// target was not there, say.
        refused: u32,
        /// One of them changed the screen.
        changed: bool,
        /// How many replies in a row, this one the last, came to nothing: they changed nothing on
        /// the screen, their model learned nothing new, and nobody cut them short.
        idle: u32,
        /// How long nothing it did has changed the screen. This and the two counts begin anew
        /// when it gets the right to act, when the user says something, and after a wait it was asked to
        /// make.
        still: Duration,
    },
    /// It goes on after a wait it was asked to make, or a pause of the task: how it got on before
    /// says nothing of how it does now.
    Waited,
    /// It showed the user this.
    Said(String),
    /// It asks the user this. When its model does, they see it once this was read, and not at all
    /// when the right to act goes elsewhere then.
    Asked(String),
    /// Its model wants this member of the team to go on in its place ([`Member::acquainted`]).
    /// Nothing comes of it but what the team does.
    HandsOver(String),
    /// Its model did not answer, or its replies gave no command, too often in a row, or it sees no
    /// way on in work it is kept at ([`Goal::kept_at`]). In a persistent task that goes on as
    /// before unless the team does something about it; other work ends with this as failed.
    Stalled {
        why: RightMoved,
        /// As the end of a sentence about it.
        what: Wording,
        /// Each command of its last reply with what became of it, as in a [`Did::Round`].
        lines: Vec<String>,
        /// Another had better go on, if one can. Otherwise it is only asked again a while later,
        /// and what is in its way may go by itself.
        stuck: bool,
    },
    /// What it is about, in its own words ([`super::Cx::report`]).
    Reports(String),
    /// It gave work to this member.
    Gave { to: String, what: String },
    /// Work it had given to this member is over.
    Over { of: String, done: Done },
}

impl Event {
    /// The same, with other names for the members in it.
    fn called(self, other: impl Fn(&str) -> String) -> Self {
        let did = match self.did {
            Did::HandsOver(to) => Did::HandsOver(other(&to)),
            Did::Gave { to, what } => Did::Gave {
                to: other(&to),
                what,
            },
            Did::Over { of, done } => Did::Over {
                of: other(&of),
                done,
            },
            did => did,
        };
        Self {
            who: other(&self.who),
            did,
        }
    }
}

impl Job {
    /// The member that does it.
    pub fn who(&self) -> &str {
        &self.who
    }

    pub fn running(&self) -> bool {
        self.told.done.borrow().is_none()
    }

    /// Waits for its end, and says what came of it. It may be waited for in a `select!`, and
    /// more than once.
    pub async fn done(&self) -> Done {
        over(&self.told).await
    }

    /// What it does from now on; asked for the first time, from its beginning.
    pub fn events(&self) -> Events {
        let first = (self.told.first.lock().expect("no holder panics")).take();
        Events {
            told: self.told.clone(),
            next: first.unwrap_or_else(|| self.told.events.subscribe()),
            inside: self.inside.clone(),
        }
    }

    /// Tells it something it may use: it goes on with what it does.
    pub fn tell(&self, text: impl Into<String>) {
        self.words(text.into(), false);
    }

    /// Gives it other instructions: what it had ready under the old ones is not carried out, and
    /// then it is told.
    pub fn instruct(&self, text: impl Into<String>) {
        self.words(text.into(), true);
    }

    fn words(&self, text: String, instructs: bool) {
        let words = Words {
            text,
            by: By::Member(self.by.clone()),
            instructs,
        };
        self.shared.order(
            self.of,
            Order::Tell {
                job: self.id,
                words,
            },
        );
    }

    /// Has it look at the screen now, or as soon as its reply under way is over, when it only looks
    /// on ([`super::Cx::beside`]).
    pub fn look(&self) {
        self.shared.order(self.of, Order::Look(self.id));
    }

    /// Its rounds are counted anew ([`Did::Round`]): it is known to be getting on.
    pub fn count_anew(&self) {
        self.shared.order(self.of, Order::CountAnew(self.id));
    }

    /// Ends it, and all it gave out: nothing it had ready is carried out any more.
    pub fn stop(&self) {
        self.shared.order(self.of, Order::Stop(self.id));
    }
}

async fn over(told: &Told) -> Done {
    let mut done = told.done.subscribe();
    let done = done.wait_for(Option::is_some).await;
    let done = done.expect("`told` is held, and its sender in it");
    done.clone().expect("just waited for")
}

impl IntoFuture for Job {
    type Output = Done;
    type IntoFuture = BoxFuture<Done>;

    fn into_future(self) -> Self::IntoFuture {
        let told = self.told;
        Box::pin(async move { over(&told).await })
    }
}

/// What a job does, as it goes ([`Job::events`]).
pub struct Events {
    told: Arc<Told>,
    next: broadcast::Receiver<Event>,
    inside: Option<Arc<Inside>>,
}

impl Events {
    /// `None` once the job is over and all of it was read. For one that reads too slowly the
    /// oldest are left out.
    pub async fn next(&mut self) -> Option<Event> {
        let event = self.newest().await?;
        Some(match &self.inside {
            Some(inside) => event.called(|name| inside.within(name).into()),
            None => event,
        })
    }

    async fn newest(&mut self) -> Option<Event> {
        use broadcast::error::{RecvError, TryRecvError};
        let mut done = self.told.done.subscribe();
        loop {
            // Asked first: nothing is told of it after that.
            let over = done.borrow().is_some();
            match self.next.try_recv() {
                Ok(event) => return Some(event),
                Err(TryRecvError::Lagged(_)) => continue,
                Err(TryRecvError::Closed) => return None,
                Err(TryRecvError::Empty) if over => return None,
                Err(TryRecvError::Empty) => {}
            }
            tokio::select! {
                event = self.next.recv() => match event {
                    Ok(event) => return Some(event),
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return None,
                },
                // The sender is in `told`.
                _ = done.changed() => {}
            }
        }
    }
}
