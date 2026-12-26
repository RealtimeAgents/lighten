//! The check beside a request after a reply that acted ([`crate::DoneCheckConfig`]): is the task
//! finished? A sure yes that comes before the reply has acted ends the task.

use std::collections::HashMap;
use std::sync::Arc;

use ra_model::{Model, Thresholds};
use ra_protocol::ReceiptStatus;
use ra_words::Wording;
use serde_json::json;

use super::asks::{Over, Purpose, Put};
use super::judge::{Ask, Judge};
use crate::ability::{Answer, Read, Typed};
use crate::config::{AgentConfig, CheckWhen};
use crate::prompt;
use crate::session::request::requests::Stream;
use crate::session::{Cut, Run, Session, What};

impl Judge {
    /// The model that checks whether the task is finished at the time `when`, if the agent's
    /// configuration asks for that; `own` is the agent's model. The one it names is among `models`
    /// ([`crate::member::ours::can_ask`]).
    pub(in crate::session) fn of_agent(
        agent: &AgentConfig,
        own: &Arc<dyn Model>,
        models: &HashMap<String, Arc<dyn Model>>,
        when: CheckWhen,
    ) -> Option<Self> {
        let config = agent.done_check.as_ref();
        let config = config.filter(|config| config.when == when)?;
        let model = config.model.as_ref().map_or(own, |name| &models[name]);
        let sure = config.confidence;
        Some(Self {
            ability: Arc::new(Typed {
                model: model.clone(),
                thresholds: Thresholds {
                    yes: sure,
                    no: sure,
                },
            }),
        })
    }
}

impl Session {
    /// The check that goes beside agent `i`'s request now: when it acts and has a checker, its
    /// latest reply, not told of yet, ran an action, and the user has said nothing since.
    pub(in crate::session) fn check_beside(&self, i: usize) -> Option<Put> {
        let agent = &self.agents[i];
        let checker = agent.checker.as_ref()?;
        let task = self.task.as_ref()?;
        let frame = self.world.frame.as_ref()?;
        let last = agent.mind.last.as_ref().filter(|last| !last.reported)?;
        let applied = last.cmds.iter().any(|cmd| match &cmd.what {
            What::Action(id) => self
                .world
                .actions
                .get(id)
                .and_then(|track| track.fin.as_ref())
                .is_some_and(|fin| fin.status == ReceiptStatus::Applied),
            _ => false,
        });
        // A yes about the task ends no work that is a part of it.
        if i != self.actor
            || !self.members.whole(i)
            || !applied
            || task.user.len() > agent.mind.seen_user
            || self.over_budget()
            || self.jobs_under_way()
        {
            return None;
        }
        let ask = Ask::finished(task, &self.lines(last), None);
        let sure = checker.ability.thresholds;
        let read: Read = Arc::new(move |text, _| prompt::finished(text, sure));
        Some(Put {
            ability: checker.ability.clone(),
            inquiry: ask.inquiry(vec![frame.jpeg.clone()], read),
            agents: vec![i],
            basis: frame.meta.frame_id,
            limit: None,
            purpose: Purpose::Check,
            step: None,
        })
    }

    /// The check answered, or failed. A sure yes ends the task, unless the reply has acted.
    pub(in crate::session) fn checked(&mut self, over: Over) {
        let run = self.agents[over.agent].mind.run.as_mut();
        let run = run.expect("a check answers while its reply is read");
        run.check = None;
        let (acts, check_of) = (run.acts, run.call.reply_id.clone());
        let yes = over.answer().is_some_and(Answer::is_for);
        let outcome = if acts > 0 {
            "too late"
        } else if yes && self.may_be_done() {
            "ended the task"
        } else {
            "not finished"
        };
        let more = json!({
            "check_of": check_of,
            "answer": over.text,
            "confidence": over.answer().and_then(|answer| answer.sure),
            "outcome": outcome,
        });
        self.settle(&over.call, over.end, more);
        if outcome == "ended the task" {
            if self.members.on() {
                self.stop_run(over.agent, Cut::Ended);
            }
            self.done_stands(over.agent, Wording::default());
        }
    }

    /// The reply is over, or cut, before its check `id` answered. The check of a reply the user cut
    /// in on is cancelled; any other is let finish for its cost.
    pub(in crate::session) fn check_too_late(&mut self, run: &Run, id: u64) {
        let stream = match run.stopped {
            Some(Cut::Steered | Cut::Lost | Cut::Over | Cut::Taken) => Stream::BrokenOff,
            _ => Stream::RunsOn,
        };
        self.check_is_late(id, &run.call.reply_id, stream);
    }
}
