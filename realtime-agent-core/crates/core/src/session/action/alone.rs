//! Actions that are no line of a model's reply go by the same hand as those that are
//! (`session/action/act.rs`): each needs a [`Permit`](crate::hand::Permit), given for the work it was
//! decided for and under the right to act there is, and is sent, counted and followed in one way.
//! What each kind goes without of what a reply's line goes through is said here, for all of them
//! ([`By::goes`]).

use std::borrow::Cow;

use ra_protocol::{Action, Confirm, Geometry, Guard};
use tokio::sync::oneshot;

use super::effect::Screen;
use super::looks::BySteps;
use crate::cx::Work;
use crate::hand::{Check, Place, Proposal};
use crate::locate::{self, Found};
use crate::progress::Step;
use crate::session::members::replaced::{Begun, Came, Of};
use crate::session::{Dispatch, Session, Stamps, Task, TaskState, on_screen};
use crate::{NotPlaced, Placed};

/// Whose action it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::session) enum By {
    /// The policy's that works for the task (`policy/mod.rs`).
    Policy,
    /// The one the Live agent keeps, which acts whether there is a task or not.
    OwnPolicy,
    /// What a policy left down is let go of, by the agent that goes on without it.
    LetGo,
    /// An instant command's (`instants.rs`).
    Instant,
    /// That of a client outside the shell. It has a right to act of its own, which the gate gave
    /// it, and its leave is asked for from there ([`crate::Outside::MayGo`]).
    Client,
}

/// What an action goes through besides its permit and the gate's checks, which none goes without.
pub(in crate::session) struct Goes {
    /// The shell and a model may be asked where it lands, and it waits for them.
    pub(in crate::session) asks_where: bool,
    /// The hand's own `check` is asked whether it goes.
    checked: bool,
    /// It is the task's: it goes only while the task runs, and is one of those the task may take
    /// ([`crate::Config::task_max_actions`]).
    of_task: bool,
    /// What is different after it is looked up, and the hand's `verify` has the last word on that.
    followed: bool,
}

impl By {
    /// Whoever's it is, the question it brings is put to the user first. The reviewers a team is
    /// configured with are asked about none: where every action is reviewed there is no policy, what the user said goes to the model, and a client is refused. Nor are a hand's
    /// `find` and `act`, which are for what its members write.
    pub(in crate::session) const fn goes(self) -> Goes {
        match self {
            // It acts at the pace of the frames, so nothing is asked for it that takes time. What
            // it was decided on goes with it instead, and the gate checks that ([`Guard`]); what
            // came of it the policy sees on the next frame.
            By::Policy => Goes {
                asks_where: false,
                checked: false,
                of_task: true,
                followed: false,
            },
            By::OwnPolicy => Goes {
                asks_where: false,
                checked: false,
                of_task: false,
                followed: false,
            },
            // It lands nowhere and does no harm, whatever is in front.
            By::LetGo => Goes {
                asks_where: false,
                checked: false,
                of_task: false,
                followed: false,
            },
            // The user's own word: nobody is asked about it, and no task has it on its account. It
            // lands where the pointer is, or nowhere.
            By::Instant => Goes {
                asks_where: false,
                checked: false,
                of_task: false,
                followed: true,
            },
            // It decides by the screen it is shown, and is shown it again after its actions, with
            // what the gate said of each: it sees for itself what came of them.
            By::Client => Goes {
                asks_where: true,
                checked: true,
                of_task: false,
                followed: false,
            },
        }
    }
}

/// An action of no reply, ready to go but for where it lands.
pub(in crate::session) struct Alone {
    pub(in crate::session) by: By,
    /// The number of the task it is of; 0 for one of none.
    pub(in crate::session) task: u64,
    /// Whose right to act it goes under.
    pub(in crate::session) agent: usize,
    /// The work it was decided for.
    pub(in crate::session) work: Work,
    /// Its id, when who decided on it gave it one.
    pub(in crate::session) id: Option<String>,
    /// What the records call where it came from; no reply of a model has this id.
    pub(in crate::session) reply_id: String,
    pub(in crate::session) line: String,
    pub(in crate::session) action: Action,
    /// The question to the user before it.
    pub(in crate::session) confirm: Option<String>,
    pub(in crate::session) guard: Option<Guard>,
    pub(in crate::session) stamps: Stamps,
    /// Of the frame it was decided on.
    pub(in crate::session) geometry: Geometry,
    /// What the user reads of it, when it is a step of the task they follow.
    pub(in crate::session) step: Option<String>,
}

/// Why one was not sent.
pub(in crate::session) enum Unsent {
    /// Its work is over, or the right to act.
    NoRight(&'static str),
    /// Where it was to land is not there.
    NoTarget(String),
}

impl Session {
    /// Sends it, where `find` says it lands. Returns its id.
    pub(in crate::session) fn goes_alone(
        &mut self,
        a: Alone,
        find: impl FnOnce(&mut Self, &Alone) -> Result<Option<Found>, Unsent>,
    ) -> Result<String, Unsent> {
        let goes = a.by.goes();
        if a.work != self.work {
            return Err(Unsent::NoRight("the work it was meant for is over"));
        }
        let runs = |task: &Task| task.state == TaskState::Running;
        if !self.has_right(a.agent) || goes.of_task && !self.task.as_ref().is_some_and(runs) {
            return Err(Unsent::NoRight("the agent did not hold the right to act"));
        }
        let found = find(self, &a)?;
        let permit = self.permit_alone(a.agent, a.stamps.frame_id, a.action, found);
        let id = a.id.unwrap_or_else(|| {
            self.next_action += 1;
            format!("a{}", self.next_action)
        });
        let step = a.step.map(|description| {
            let (kind, points) = on_screen(&permit.action, a.geometry);
            Step::Action {
                action_id: id.clone(),
                reply_id: a.reply_id.clone(),
                agent: self.agents[a.agent].config.name.clone(),
                line: a.line.clone(),
                description: Some(description),
                kind,
                points,
            }
        });
        let shown = (self.world.frame.as_ref()).filter(|_| goes.followed);
        let screen = shown.map(|frame| Screen::of(&frame.meta));
        self.dispatch(Dispatch {
            in_pixels: a.line.clone(),
            task: a.task,
            agent: permit.agent,
            action_id: id.clone(),
            reply: None,
            apart: false,
            reply_id: a.reply_id,
            line: a.line,
            stamps: a.stamps,
            action: permit.action,
            confirm: a.confirm.map(|text| Confirm {
                text: text.into(),
                timeout_ms: self.config.confirm_timeout_ms,
                about: None,
                folder: None,
            }),
            guard: a.guard,
            steps: step.is_some() || goes.followed,
            screen,
            located: permit.found,
            more: false,
            anyway: false,
        });
        if goes.followed
            && self.replaced.with(permit.agent).hand.is_some()
            && let Some(track) = self.world.actions.get_mut(&id)
        {
            track.by_steps = Some(Box::new(BySteps::new(permit.work)));
        }
        if let Some(task) = self.task.as_mut().filter(|_| goes.of_task) {
            task.actions += 1;
        }
        if let Some(step) = step {
            self.step(a.task, step);
        }
        Ok(id)
    }

    // ---- a client outside the shell ----

    /// It is known where the client's action lands, which it named by `said`; `None` for one
    /// without a point. The hand's `check` is asked, when it has one, and the client is told.
    pub(super) fn client_lands(&mut self, client: Client, said: &str, found: Option<Found>) {
        let mut action = client.action.clone();
        let mut placed = Placed {
            action: action.clone(),
            frame: None,
            how: String::new(),
            confirm: None,
            pid: None,
            control: None,
        };
        if let Some(found) = &found {
            locate::aim(&mut action, found.at);
            let sight = self.sight_confirm(found, said, None);
            placed = Placed {
                action,
                frame: found.frame,
                how: found.words(),
                confirm: sight.map(|confirm| confirm.text.into()),
                pid: found.pid,
                control: found.control.clone(),
            };
        }
        let with = self.replaced.with(self.actor);
        if !By::Client.goes().checked || with.hand.is_none() {
            let _ = client.answer.send(Ok(placed));
            return;
        }
        let (agent, limit) = (self.actor, with.hand_limits.check);
        let begun = {
            let frame = self.world.frame.as_ref();
            let frame = frame.expect("a client acts on a frame there was");
            let a = Proposal {
                work: self.work,
                who: Cow::Borrowed(&client.name),
                number: self.replaced.next_line(),
                line: Cow::Borrowed(&client.line),
                action: Cow::Borrowed(&client.action),
                confirm: client.confirm.as_deref().map(Cow::Borrowed),
                // What its user wants is not known here.
                task: Cow::Borrowed(""),
                said: Cow::Borrowed(&[]),
                frame: frame.meta.frame_id,
                picture: Cow::Borrowed(&frame.jpeg),
            };
            let place = Place::of(found.as_ref());
            (self.replaced).begin(agent, Some(self.work), limit, Came::Check, |with, cx| {
                with.a_hand().check(cx, &a, &place)
            })
        };
        let of = Of::Client(Box::new((client, placed)));
        match begun {
            Begun::Base => self.client_checked(of, Some(Check::Go)),
            Begun::Now(check) => {
                self.note_step(&Came::Check(Some(check.clone())), agent, &of, None);
                self.client_checked(of, Some(check));
            }
            Begun::Later(future) => self.replaced.drive(of, future),
        }
    }

    /// What the hand's `check` came to; `None` when its time was over.
    pub(in crate::session) fn client_checked(&mut self, of: Of, check: Option<Check>) {
        let Of::Client(asked) = of else {
            unreachable!("the check of a client's action");
        };
        let (client, mut placed) = *asked;
        let _ = client.answer.send(match question(check, &client.line) {
            Ok(question) => {
                placed.confirm = placed.confirm.or(question);
                Ok(placed)
            }
            Err(why) => Err(NotPlaced::Refused(why)),
        });
    }
}

/// An action of a client outside the shell, on its way ([`crate::Locate`]).
pub(in crate::session) struct Client {
    pub(in crate::session) work: Work,
    pub(in crate::session) name: String,
    pub(in crate::session) line: String,
    pub(in crate::session) action: Action,
    /// The question it has the user asked itself.
    pub(in crate::session) confirm: Option<String>,
    pub(in crate::session) answer: oneshot::Sender<Result<Placed, NotPlaced>>,
}

/// What a hand's `check` of the action of `line` comes to: the question to the user before it, if
/// there is one, or why it does not go. `None` when its time was over.
pub(in crate::session) fn question(
    check: Option<Check>,
    line: &str,
) -> Result<Option<String>, String> {
    match check {
        Some(Check::Go) => Ok(None),
        Some(Check::Ask(question)) => Ok(Some(question)),
        Some(Check::No(why)) => Err(why),
        None => Ok(Some(format!(
            "`{}` was not checked in time. Do it?",
            line.trim()
        ))),
    }
}
