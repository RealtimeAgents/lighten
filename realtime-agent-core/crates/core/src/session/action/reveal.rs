//! Acting on a control that is scrolled out of sight: there is nothing at its place on the
//! picture, so it is brought into view first ([`Action::Reveal`], through the gate like any
//! action, once the agent holds the right to act); when the screen is at rest it is looked for
//! again on the newest frame, and the action goes where it is now. The turn-based agents and Live
//! both keep the [`Revealing`] of the action it is for, and ask until it is there.

use std::task::{Poll, ready};

use ra_protocol::{Action, ElementRole, FrameId, ReceiptStatus};
use tokio::time::Instant;

use super::effect::Screen;
use super::locate::{Basis, Locate};
use crate::locate::{self, Found, NOWHERE, Want};
use crate::prompt;
use crate::session::{Call, Cmd, Dispatch, Run, Session, Stamps, Track, What};

/// A control being brought into view.
pub(in crate::session) struct Revealing {
    /// The scroll, and what the records and the model call it.
    pub(in crate::session) action_id: String,
    pub(in crate::session) line: String,
    role: ElementRole,
    name: String,
    /// The number the model named it by.
    number: Option<u32>,
    /// Others were called the same: without its number it is not told from them.
    alike: bool,
    window: Option<(i64, u32)>,
    /// Once the screen was at rest: the control, looked for again, and the frame it is looked for
    /// on.
    pub(in crate::session) again: Option<(u64, FrameId)>,
}

/// Whether what was found cannot be acted on where it is.
pub(in crate::session) fn far(found: &Found) -> bool {
    found
        .control
        .as_ref()
        .is_some_and(|control| control.out_of_sight)
}

impl Session {
    /// Sends the scroll that brings the control of `found` into view, for an action of agent
    /// `agent`'s reply `call` that was decided on `screen`.
    pub(in crate::session) fn reveal(
        &mut self,
        agent: usize,
        call: &Call,
        found: &Found,
        stamps: Stamps,
        screen: &Screen,
    ) -> Revealing {
        let control = found.control.as_ref().expect("it is far");
        let name = control
            .name
            .clone()
            .expect("a control out of sight is known by its name");
        let line = format!("reveal {} \"{name}\"", prompt::role_words(control.role));
        let alike = self.world.numbers.called(control.role, &name) > 1;
        self.next_action += 1;
        let action_id = format!("a{}", self.next_action);
        self.dispatch(Dispatch {
            in_pixels: line.clone(),
            task: call.task,
            agent,
            action_id: action_id.clone(),
            reply: Some(call.reply_id.clone()),
            apart: false,
            reply_id: call.reply_id.clone(),
            line: line.clone(),
            stamps,
            action: Action::Reveal {
                role: control.role,
                name: name.clone(),
                rect: control.rect,
            },
            confirm: None,
            guard: None,
            // The step the user follows is the action it is for.
            steps: false,
            screen: Some(screen.clone()),
            located: None,
            more: false,
            anyway: false,
        });
        Revealing {
            action_id,
            line,
            role: control.role,
            name,
            number: found.number,
            alike,
            window: screen.window,
            again: None,
        }
    }

    /// Where the control is now, for the action of `line`, once it is in view; or why the action
    /// is not sent.
    pub(super) fn revealed(
        &mut self,
        agent: usize,
        line: &str,
        on: &mut Revealing,
    ) -> Poll<Result<Found, String>> {
        let what = format!("the {} `{}`", prompt::role_words(on.role), on.name);
        let (result, frame) = match on.again {
            Some((id, frame)) => match self.located(id) {
                Some(result) => (result, frame),
                None => return Poll::Pending,
            },
            None => {
                let track = self.world.actions.get(&on.action_id);
                if track.is_some_and(Track::open) {
                    return Poll::Pending;
                }
                let applied = track
                    .and_then(|track| track.fin.as_ref())
                    .is_some_and(|fin| fin.status == ReceiptStatus::Applied);
                if !applied {
                    let why = track
                        .and_then(Track::outcome)
                        .unwrap_or_else(|| "another task began".to_string());
                    return Poll::Ready(Err(format!(
                        "{what} is out of sight and was not brought into view: {why}"
                    )));
                }
                let newest = &self.world.frame.as_ref().expect("it ran on a frame").meta;
                // A frame from before the scroll shows it where it was.
                let track = track.expect("it was applied");
                let rest = track.settled.as_ref().and_then(|settled| settled.frame_id);
                let began = track.times.as_ref().and_then(|times| times.inject_start_us);
                if rest.is_some_and(|rest| newest.frame_id < rest)
                    || began.is_some_and(|began| newest.captured_us <= began)
                {
                    return Poll::Pending;
                }
                let (frame, geometry) = (newest.frame_id, newest.geometry);
                let screen = Screen::of(newest);
                // One called the same in another window is another control.
                if screen.window != on.window {
                    return Poll::Ready(Err(format!(
                        "{what} was brought into view, and then another window came to the front"
                    )));
                }
                // Its number tells it from others called the same, when it still has it.
                let numbered = on.number.and_then(|number| {
                    let numbers = &self.world.numbers;
                    let meant = numbers.meant(number, numbers.now())?;
                    let same = !meant.gone
                        && meant.element.role == on.role
                        && meant.element.name.as_ref() == Some(&on.name)
                        && !meant.element.out_of_sight;
                    same.then(|| Want::numbered(number, None, Some(meant)))
                });
                let want = numbered.unwrap_or_else(|| Want::control(on.role, &on.name, NOWHERE));
                let basis = Basis {
                    frame,
                    geometry,
                    screen: &screen,
                };
                match self.locate(agent, line, want, basis, true) {
                    Locate::Now(result) => (result, frame),
                    Locate::Later(id) => {
                        on.again = Some((id, frame));
                        return Poll::Pending;
                    }
                }
            }
        };
        Poll::Ready(match result {
            Ok(found) if on.alike && found.number.is_none() && !far(&found) => Err(format!(
                "{what} was brought into view, and which of those called so it is cannot be told \
                 now. Take its number from the newest list"
            )),
            Ok(mut found) if found.control.is_some() && !far(&found) => {
                found.frame = Some(frame);
                Ok(found)
            }
            Ok(_) => Err(format!("{what} is still out of sight after a scroll to it")),
            Err(missed) => Err(format!(
                "{what} was out of sight, and after a scroll to it {}",
                self.missed(&missed, &on.name)
            )),
        })
    }

    /// The action of `line`, which agent `i`'s reply `run` is reading, on a control that is in
    /// view: `located` itself when it is, else once it has been brought there. `Pending` meanwhile,
    /// and `Err` with why when it cannot be.
    pub(super) fn run_reveal(
        &mut self,
        i: usize,
        run: &mut Run,
        line: &str,
        at: Instant,
        located: Option<Found>,
        action: &mut Action,
    ) -> Poll<Result<Option<Found>, String>> {
        let Some(found) = located.as_ref().filter(|found| far(found)) else {
            return Poll::Ready(Ok(located));
        };
        let Some(on) = run.revealing.as_mut() else {
            let on = self.reveal(i, &run.call, found, run.stamps(at), &run.screen);
            // What became of it is told beside the reply's own actions.
            run.cmds.push(Cmd {
                line: on.line.clone(),
                what: What::Action(on.action_id.clone()),
            });
            run.progress = true;
            run.revealing = Some(on);
            return Poll::Pending;
        };
        let result = ready!(self.revealed(i, line, on));
        run.revealing = None;
        Poll::Ready(result.map(|found| {
            locate::aim(action, found.at);
            run.located = Some((line.to_string(), Locate::Now(Ok(found.clone()))));
            Some(found)
        }))
    }
}

impl Run {
    /// The path of an action whose line arrived at `line`, sent now.
    pub(in crate::session) fn stamps(&self, line: Instant) -> Stamps {
        Stamps {
            frame_id: self.basis,
            frame_captured_us: self.frame_captured_us,
            frame_sent_us: self.frame_sent_us,
            frame_received: self.frame_received,
            request_sent: self.call.sent,
            first_byte: self.first_byte,
            first_text: self.first_text,
            line,
            act_sent: Instant::now(),
        }
    }
}
