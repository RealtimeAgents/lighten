//! What is different on the screen after an action that ran (`effect.rs`), looked up when the gate
//! says that the screen is at rest after it, or that nothing changed for as long as it waits for a
//! change. Whoever acts, the card and the gate are told the same. Who waits for it on purpose, Live
//! for its call, a hand or a team, is told before that what is different near the action.

use std::borrow::Cow;

use ra_protocol::{Action, CoreMessage, Reason, ReceiptStatus};

use super::effect::{Effect, Since};
use crate::cx::Work;
use crate::hand::{Ran, Sent};
use crate::progress::Step;
use crate::session::members::replaced::{Begun, Came, Of};
use crate::session::{Session, Track};

/// An action sent for an agent with a hand of its own making ([`crate::hand::Parts`]).
pub(in crate::session) struct BySteps {
    work: Work,
    /// What the base found different, while the hand looks for itself.
    found: Option<Effect>,
}

impl BySteps {
    pub(in crate::session) fn new(work: Work) -> Self {
        Self { work, found: None }
    }
}

impl Track {
    /// Whether it is looked up what is different after it: it ran, or the shell read back that
    /// nothing came of it.
    pub(in crate::session) fn watched(&self) -> bool {
        self.look.is_some()
            && self.fin.as_ref().is_some_and(|fin| {
                fin.status == ReceiptStatus::Applied || fin.reason == Some(Reason::NoEffect)
            })
    }

    /// Whether that is not known yet.
    pub(in crate::session) fn looking(&self) -> bool {
        self.watched() && self.effect.is_none()
    }

    /// What is different after it, as far as it was looked up.
    pub(in crate::session) fn since(&self) -> Option<&Effect> {
        let soon = self.look.as_ref().and_then(|look| look.soon.as_ref());
        self.effect.as_ref().or(soon)
    }

    /// Whether nothing more is to come of it for who waits for no more than what is near it, which
    /// can be known before the screen is at rest.
    pub(in crate::session) fn known(&self) -> bool {
        !self.open() || self.since().is_some()
    }

    /// When its first and last events were posted, on the shell's clock.
    pub(in crate::session) fn posted_us(&self) -> Option<(u64, u64)> {
        let times = self.times.as_ref()?;
        times.inject_start_us.zip(times.inject_end_us)
    }
}

impl Session {
    /// Looks up what is different after the actions that ran.
    pub(in crate::session) fn looks(&mut self) {
        let newest = (self.world.frame.as_ref()).map(|frame| (frame.meta.frame_id, frame.numbers));
        let due = |track: &Track| {
            let look = track.look.as_ref().expect("it is looked at");
            // Live, a hand and a team go on as soon as there is something near the action.
            let waits = || {
                self.is_live(track.agent)
                    || track.by_steps.is_some()
                    || self.agents[track.agent].config.thinks()
            };
            !track.unsettled() || look.soon.is_none() && look.seen != newest && waits()
        };
        let mut looking: Vec<String> = (self.world.actions.iter())
            .filter(|(_, track)| track.looking() && due(track))
            // The hand has not said yet.
            .filter(|(_, track)| track.by_steps.as_ref().is_none_or(|by| by.found.is_none()))
            .map(|(id, _)| id.clone())
            .collect();
        looking.sort();
        for id in looking {
            let effect = self.looked(&id);
            let track = self.world.actions.get_mut(&id).expect("seen above");
            track.look.as_mut().expect("seen above").seen = newest;
            if let Some(effect) = effect {
                self.hand_looks(&id, effect);
            }
        }
    }

    /// What is different on the newest frame since the action `id`; until the frame has come that
    /// the screen came to rest on, only what is told before that.
    fn looked(&self, id: &str) -> Option<Effect> {
        let track = &self.world.actions[id];
        let fin = track.fin.as_ref().expect("it ran");
        if fin.status != ReceiptStatus::Applied {
            // What the shell read back is as it was, and it says what that is.
            let text = fin.detail.clone().unwrap_or_default();
            return Some(Effect {
                changed: false,
                text,
            });
        }
        let frame = self.world.frame.as_ref()?;
        let settled = track.settled.as_ref();
        let at_rest = settled.is_some_and(|settled| {
            settled
                .frame_id
                .is_none_or(|rest| frame.meta.frame_id >= rest)
        });
        if settled.is_some() && !at_rest {
            return None;
        }
        let changed = settled.is_some_and(|settled| settled.first_change_us.is_some());
        if frame.hidden {
            let text = "the screen is hidden since".to_string();
            return at_rest.then_some(Effect { changed, text });
        }
        // A wait changes nothing.
        let others = (self.world.actions.iter())
            .filter(|(other, track)| *other != id && !matches!(track.action, Action::Wait { .. }));
        let ours = others.filter_map(|(_, track)| {
            let (start_us, _) = track.posted_us()?;
            let settled = track.settled.as_ref();
            Some((start_us, settled.map_or(u64::MAX, |s| s.settled_us)))
        });
        let since = Since {
            action: &track.action,
            look: track.look.as_ref()?,
            past: &self.world.past,
            frame: &frame.meta,
            jpeg: &frame.jpeg,
            posted_us: track.posted_us()?,
            ours: ours.collect(),
            changed,
            into: (track.way.as_ref()).and_then(|way| way.into.as_ref()),
        };
        let (effect, soon) = since.effect();
        (at_rest || soon).then_some(effect)
    }

    /// The base found `effect` after the action `id`: the agent's hand may say otherwise, when it
    /// was sent for the work under way.
    fn hand_looks(&mut self, id: &str, effect: Effect) {
        let track = &self.world.actions[id];
        let work = track.by_steps.as_ref().map(|by| by.work);
        let posted = track.posted_us();
        let (Some(work), Some((start_us, _))) = (work.filter(|work| *work == self.work), posted)
        else {
            return self.base_found(id, effect);
        };
        let agent = track.agent;
        let begun = {
            let frame = self.world.frame.as_ref().expect("it was sent on one");
            let since = |track: &&Track| track.posted_us().is_some_and(|(at, _)| at > start_us);
            let sent = Sent {
                work,
                id: Cow::Borrowed(id),
                line: Cow::Borrowed(&track.line),
                action: Cow::Borrowed(&track.action),
                ran: Some(Ran {
                    before: (self.world.past.before(start_us))
                        .map(|shown| Cow::Borrowed(shown.jpeg())),
                    after: Cow::Borrowed(&frame.jpeg),
                    looks: Cow::Borrowed(&effect),
                    beside: (self.world.actions.values().filter(since))
                        .map(|track| Cow::Borrowed(track.line.as_str()))
                        .collect(),
                }),
            };
            let limit = self.replaced.with(agent).hand_limits.verify;
            (self.replaced).begin(agent, Some(work), limit, Came::Verify, |with, cx| {
                with.a_hand().verify(cx, &sent)
            })
        };
        let of = Of::Action(id.to_string());
        match begun {
            Begun::Base => self.base_found(id, effect),
            Begun::Now(said) => {
                self.note_step(&Came::Verify(Some(said.clone())), agent, &of, None);
                self.note_effect(id, said);
            }
            Begun::Later(future) => {
                self.replaced.drive(of, future);
                let track = self.world.actions.get_mut(id).expect("seen above");
                track.by_steps.as_mut().expect("seen above").found = Some(effect);
            }
        }
    }

    /// The hand has said what is different after the action `id`; without `said` it says nothing
    /// of it any more, and what the base found stands.
    pub(in crate::session) fn hand_looked(&mut self, id: &str, said: Option<Effect>) {
        let by = (self.world.actions.get_mut(id)).and_then(|track| track.by_steps.as_mut());
        if let Some(found) = by.and_then(|by| by.found.take()) {
            self.note_effect(id, said.unwrap_or(found));
        }
    }

    /// What the base found stands: for good once the screen is at rest, and until then for who
    /// waits for no more.
    fn base_found(&mut self, id: &str, effect: Effect) {
        let track = self.world.actions.get_mut(id).expect("the caller has it");
        match (track.unsettled(), &mut track.look) {
            (true, Some(look)) => look.soon = Some(effect),
            _ => self.note_effect(id, effect),
        }
    }

    fn note_effect(&mut self, id: &str, effect: Effect) {
        self.send(CoreMessage::Effect(ra_protocol::Effect {
            action_id: id.to_string(),
            changed: effect.changed,
        }));
        let track = self.world.actions.get_mut(id).expect("the caller has it");
        track.effect = Some(effect.clone());
        let (task, steps) = (track.task, track.steps);
        self.record_action(id);
        if steps {
            let step = Step::Effect {
                action_id: id.to_string(),
                changed: effect.changed,
                text: effect.text,
            };
            self.step(task, step);
        }
        self.tell_late(id);
    }
}
