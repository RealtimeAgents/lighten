//! The two switches the user has beside the task, Live and Persistent, and how the session stands:
//! the shell shows and allows what it says, and decides nothing itself.

use ra_words::Wording;
use serde::Serialize;

use crate::session::task::operations::Operation;
use crate::session::{Session, Task, TaskState};
use crate::{AgentConfig, Phase, What};

/// How a session stands, for the shell to show.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Standing {
    /// The task under way, or while there is none the operation.
    pub task: Option<UnderWay>,
    pub live: SwitchStands,
    pub persistent: SwitchStands,
    /// Neither a task is under way, not even a paused one, nor an operation, none is being said, and
    /// nobody acts, no client outside the shell either: another session may take this one's place.
    /// Live may be on.
    pub idle: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UnderWay {
    pub id: u64,
    pub what: What,
    pub phase: Phase,
    /// The number of the pause there is ([`crate::Step::Pause`]).
    pub pause: Option<u64>,
    /// Which of the agents holds the right to act, and with what model; none while none does.
    pub agent: Option<String>,
    pub model: Option<String>,
    /// What the user reads for the model, where that is another name; for one that has no model the
    /// title of its team.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// How many rounds it has had ([`crate::Config::limits`]).
    pub rounds: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SwitchStands {
    pub on: bool,
    /// Why it cannot be turned on as things are, for the user.
    pub why_not: Option<Wording>,
}

impl Standing {
    /// With the reasons as the user reads them.
    pub fn shown(mut self) -> Self {
        for switch in [&mut self.live, &mut self.persistent] {
            switch.why_not = switch.why_not.take().map(|why| why.shown().into());
        }
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::session) enum Switch {
    Live,
    Persistent,
}

impl Session {
    /// Why the team in use does not take this switch, with the other one as it is, for the
    /// user. That no Live agent is configured is no such reason: the shell adds one when the user
    /// first turns Live on.
    pub(in crate::session) fn why_not(&self, switch: Switch) -> Option<Wording> {
        let why = (self.config).why_not(self.live_is_on(), self.config.persistent);
        match switch {
            Switch::Live => why.live,
            Switch::Persistent => why.persistent,
        }
    }

    /// The user turned Persistent on or off.
    pub(in crate::session) fn turns_persistent(&mut self, on: bool) {
        if on && self.why_not(Switch::Persistent).is_some() {
            return self.stands_as_before();
        }
        self.config.persistent = on;
        // The other limits hold from here on.
        self.looks_at_the_time();
        // An ordinary task from here on: it waits for no interval of the other kind. One that
        // waits for something goes on from the next frame (`watch_frame`).
        if !on {
            self.troubles_over();
        }
    }

    /// A switch was not turned on: the shell is told again how things stand, which is how it
    /// hears of that.
    pub(in crate::session) fn stands_as_before(&mut self) {
        self.stood = None;
    }

    /// Tells the shell how the session stands, when that is not what it was told last.
    pub(in crate::session) fn show_standing(&mut self) {
        let standing = self.standing();
        if self.stood.as_ref() != Some(&standing) {
            // The shell's end is gone only when the session is ending.
            let _ = self.stands.send(standing.clone());
            self.stood = Some(standing);
        }
    }

    fn title(&self, agent: &AgentConfig) -> Option<String> {
        let model = agent.model_name().and_then(|name| self.called(name));
        model.or_else(|| agent.title.clone())
    }

    /// The model that agent `i` has now, and what the user reads for it: that of whoever writes its
    /// policy, while one does.
    fn works_with(&self, i: usize) -> (Option<String>, Option<String>) {
        let config = &self.agents[i].config;
        match self.writer_of(i) {
            Some(model) => (Some(model.into()), self.called(model)),
            None => (config.model_name().map(str::to_string), self.title(config)),
        }
    }

    fn standing(&self) -> Standing {
        let acts = (self.agents.iter().enumerate()).find(|(i, _)| self.has_right(*i));
        let (model, title) = acts.map_or((None, None), |(i, _)| self.works_with(i));
        let under_way = |task: &Task| UnderWay {
            id: task.id,
            what: What::Goal,
            phase: task.phase(),
            pause: self.pause_now(),
            agent: acts.map(|(_, agent)| agent.config.name.clone()),
            model: model.clone(),
            title: title.clone(),
            rounds: task.rounds(),
        };
        let at_once = |now: &Operation| UnderWay {
            id: now.id,
            what: What::Operation,
            phase: Phase::Running,
            pause: None,
            agent: acts.map(|(_, agent)| agent.config.name.clone()),
            model: model.clone(),
            title: title.clone(),
            rounds: 0,
        };
        let task = self.task.as_ref();
        let task = task.filter(|task| task.state != TaskState::Ended);
        let task = (task.map(under_way)).or_else(|| self.operation.as_ref().map(at_once));
        Standing {
            live: SwitchStands {
                on: self.live_is_on(),
                why_not: self.why_not(Switch::Live),
            },
            persistent: SwitchStands {
                on: self.config.persistent,
                why_not: self.why_not(Switch::Persistent),
            },
            idle: task.is_none() && !self.user_talks && !self.right.is_an_agent_s(),
            task,
        }
    }
}
