//! The writer in an agent's place: an agent with a model writes `policy TEXT`, and from its next
//! round on the built-in writer ([`PolicyWriter`]) is asked where its model would be, until the policy
//! is over. What the agent had of the task is laid aside meanwhile, and it is told what the policy
//! did when it has its place back; so is whoever goes on in its stead.

use std::sync::Arc;
use std::time::Duration;

use ra_model::Effort;
use serde_json::json;

use super::{At, Policies, Slot, questions};
use crate::member::ours::{Between, PolicyWriter};
use crate::round::Round;
use crate::session::request::tell::Whom;
use crate::session::task::of_task::Mind;
use crate::session::task::pause::in_words;
use crate::session::{Cut, Session, Track};

/// What an agent that acts is told besides its other rules, in a session with policies.
pub(in crate::session) const ACTOR: &str = "\n- You look at the screen once every few seconds. For what is \
faster than that there are policies: write `policy TEXT` on a line of its own, where TEXT says \
what the policy is to do, and one is written that then acts for you frame by frame, while its \
writer looks on and makes it better. Ask for one when something moves or must be answered within \
a fraction of a second, when a key is to be held down and adjusted to what shows, or when the \
same small decision comes many times, as in `policy Press the button as soon as it turns green` \
or `policy Keep the ball off the ground with the left and right keys until the round is over`. \
Ask for none for a few clicks, for reading or for filling in a form: that is done sooner by you. \
It has the mouse and the keyboard from then on; you are asked again once it is over, and told \
what it did. The rest of the task is yours then, and you may ask for another. Write nothing after \
that line.";

/// The built-in writer, in the place of an agent.
pub(super) struct Writer {
    agent: usize,
    pub(super) asked: String,
    /// The model it asks.
    pub(super) model: String,
    /// The process of the app that was in front when it began.
    pub(super) app: Option<i64>,
    /// What the agent had of the task.
    own: Mind,
    round: Option<Arc<dyn Round>>,
    /// It leaves, and why.
    leaves: Option<String>,
}

impl Policies {
    /// Whether the writer is in the place of agent `i`.
    pub(super) fn writes(&self, i: usize) -> bool {
        self.writer.as_ref().is_some_and(|it| it.agent == i)
    }

    /// What the agent whose place the writer has had of the task.
    pub(in crate::session) fn set_aside(&self) -> Option<&Mind> {
        self.writer.as_ref().map(|writer| &writer.own)
    }
}

impl Slot {
    /// How long it ran, and what it did.
    fn did(&self) -> String {
        let ran = self.over.as_ref().map_or(Duration::ZERO, |(_, ran)| *ran);
        let unit = if self.acts == 1 { "action" } else { "actions" };
        let acts = self.acts;
        format!(
            "It ran for {} and took {acts} {unit}.",
            in_words(ran.as_secs())
        )
    }
}

impl Session {
    /// Whether agent `i`'s rounds are thought up: by the team it is, or by the writer of a policy
    /// in its place.
    pub(in crate::session) fn thinks(&self, i: usize) -> bool {
        self.agents[i].config.thinks() || self.policy.writes(i)
    }

    /// The model that writes a policy in the place of agent `i`, while one does.
    pub(in crate::session) fn writer_of(&self, i: usize) -> Option<&str> {
        let writer = self.policy.writer.as_ref().filter(|it| it.agent == i);
        writer.map(|it| it.model.as_str())
    }

    /// Whether the writer has the place of the agent that acts and nothing of what it writes acts
    /// yet: until then nobody does anything with the mouse and the keyboard, and they are the user's.
    /// It takes minutes. What was done before comes to its end first.
    pub(in crate::session) fn policy_is_written(&self) -> bool {
        self.policy.writes(self.actor)
            && !self.policy_acts()
            && self.live()
            && !self.world.actions.values().any(Track::open)
    }

    /// The writer leaves the place it has, whatever it is doing.
    pub(super) fn writer_off(&mut self, why: &str) {
        if let Some(writer) = self.policy.writer.as_mut() {
            let i = writer.agent;
            writer.leaves.get_or_insert_with(|| why.into());
            self.stop_run(i, Cut::Ended);
            self.writer_leaves(i);
        }
    }

    /// The agent `i` wrote `policy TEXT`, after `acts` actions in the same reply: the writer has its
    /// place from its next round on, which begins on the screen those leave.
    pub(in crate::session) fn policy_asked(
        &mut self,
        i: usize,
        text: String,
        acts: u32,
    ) -> Result<(), String> {
        if let Some(why) = self.no_policy(i) {
            return Err(why.into());
        }
        let policy = self.config.policy.as_ref().expect("seen just now");
        if self.is_live(i) {
            return Err("you have no policy while you have work: do it with `act`".into());
        }
        if self.agents[i].config.thinks() && policy.model.is_none() {
            return Err("no model is named that writes policies (`session.policy.model`)".into());
        }
        if self.policy.asks.declined() {
            return Err(questions::DECLINED.into());
        }
        let task = self.task.as_ref().map(|task| task.id);
        self.record(
            json!({"kind": "policy_event", "event": "asked", "task": task, "detail": text}),
        );
        self.policy_to_write(i, &text);
        self.policy.asked = Some((i, text));
        if acts == 0 {
            self.agents[i].mind.wakes();
        }
        Ok(())
    }

    /// Before agent `i` is asked: the writer takes its place when it asked for a policy, and
    /// whoever acts is told what became of the last one. False while that is not known yet.
    pub(in crate::session) fn policy_first(&mut self, i: usize) -> bool {
        let asked = self.policy.asked.take_if(|(agent, _)| *agent == i);
        if let Some((_, text)) = asked {
            self.writer_begins(i, text);
        }
        let own = self.thinks(i);
        let acts = self.acts_now(i);
        let task = self.task.as_ref().map(|task| task.id);
        if let Some(slot) = self.policy.slot.as_mut().filter(|it| it.task == task) {
            let to_tell = slot.agent == i && own || slot.over.is_some() && acts;
            if to_tell && !slot.told && matches!(slot.engine, At::Away) {
                slot.looked_for = true;
                return false;
            }
            if slot.agent == i && own {
                return true;
            }
        }
        self.policy.asks.is_asked(i);
        if acts && let Some(note) = self.policy_note() {
            self.tell(Whom::Agent(i), note);
        }
        true
    }

    /// What the agent that goes on is told of the policy before, once.
    fn policy_note(&mut self) -> Option<String> {
        let left = self.policy.left.take();
        let task = self.task.as_ref().map(|task| task.id);
        let listed = self.rules().kept_to_its_list;
        let slot = self.policy.slot.as_mut();
        let ran = slot.filter(|slot| {
            slot.task == task && slot.installed && slot.over.is_some() && !slot.told
        });
        let Some(slot) = ran else {
            let (asked, why) = left?;
            return Some(format!(
                "No policy comes of what was asked for (`{asked}`): {why}. Go on by yourself, or \
                 ask again if the task needs it."
            ));
        };
        slot.told = true;
        let asked = left.map_or(String::new(), |(asked, _)| {
            format!(" asked for (`{asked}`)")
        });
        let (why, _) = slot.over.as_ref().expect("seen above");
        let did = slot.did();
        let must_not = match &slot.engine {
            At::Closed(closed) if !closed.0.transactions.is_empty() => {
                format!("\nWhat must not happen twice: {}", closed.0.transactions)
            }
            _ => String::new(),
        };
        let item = match listed {
            true => {
                " If it was for an item of the list, mark it with `item done` once the screenshot \
                 shows it."
            }
            false => "",
        };
        Some(format!(
            "The policy{asked} is over: {why}. {did} Look at the screenshot and go on with the \
             rest of the task yourself; write `done` only if all of the task is finished.{item} If \
             it did not come out as it should, ask for another one with `policy TEXT`, where TEXT \
             says what is to be different.{must_not}"
        ))
    }

    fn writer_begins(&mut self, i: usize, asked: String) {
        let policy = self.config.policy.as_ref().expect("it was asked for");
        let agent = &mut self.agents[i];
        let named = policy.model.as_ref();
        let observation = match named {
            Some(name) => self.replaced.model(name).and_then(|it| it.observation()),
            None => agent.config.observation,
        };
        let set = named.unwrap_or(&agent.config.model);
        let set = self.replaced.model(set).and_then(|it| it.effort());
        let policy_writer = PolicyWriter {
            wanted: asked.clone(),
            model: named.cloned(),
            after_round: policy.after_round.clone(),
            harder: set
                .is_some_and(|set| set < Effort::High)
                .then_some(Effort::High),
            study_steps: policy.study_steps,
            observation: observation.unwrap_or_default(),
            max_output_tokens: policy.max_output_tokens,
            between: Between::beginning(self.policy.asks.chosen()),
        };
        let mut own = Mind::new(&self.config, &agent.config);
        std::mem::swap(&mut own, &mut agent.mind);
        let mind = &mut agent.mind;
        // Its models are away or not whoever asks them; what it was not told yet the writer hears.
        std::mem::swap(&mut mind.retry, &mut own.retry);
        mind.mail.takes_over(&mut own.mail);
        mind.wakes();
        let front = self.world.frame.as_ref();
        let front = front.and_then(|frame| frame.meta.frontmost.as_ref());
        let writer = Writer {
            agent: i,
            asked,
            app: front.map(|front| front.pid),
            model: named.unwrap_or(&agent.config.model).clone(),
            own,
            round: self.replaced.puts_in(i, Some(Arc::new(policy_writer))),
            leaves: None,
        };
        self.policy.writer = Some(writer);
    }

    /// The writer in agent `i`'s place says that it is done, and why.
    pub(in crate::session) fn writer_done(&mut self, i: usize, why: &str) -> bool {
        let writer = self.policy.writer.as_mut().filter(|it| it.agent == i);
        let Some(writer) = writer else {
            return false;
        };
        writer.leaves = Some(why.into());
        true
    }

    /// Gives agent `i` its place back, when the writer in it leaves; whether it did.
    pub(in crate::session) fn writer_leaves(&mut self, i: usize) -> bool {
        let writer = self.policy.writer.take_if(|it| it.leaves.is_some());
        let Some(writer) = writer else {
            return false;
        };
        let Writer {
            asked,
            own,
            round,
            leaves,
            ..
        } = writer;
        self.replaced.puts_in(i, round);
        let mut before = std::mem::replace(&mut self.agents[i].mind, own);
        std::mem::swap(&mut self.agents[i].mind.retry, &mut before.retry);
        // It hears what the writer did meanwhile.
        for note in before.thought.heard() {
            self.tell(Whom::Agent(i), note);
        }
        let mind = &mut self.agents[i].mind;
        mind.mail.takes_over(&mut before.mail);
        mind.wakes();
        self.policy.left = Some((asked, leaves.expect("seen above")));
        true
    }
}
