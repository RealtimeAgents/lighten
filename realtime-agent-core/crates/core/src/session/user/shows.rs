//! What the user is shown: the steps of a task, words and questions of the models, how the session stands,
//! and notices of the session's own.

use ra_protocol::{CoreMessage, Show, ShowState, ShowText};
use ra_words::Wording;
use serde_json::json;
use tokio::time::Instant;

use crate::progress;
use crate::progress::{RequestKind, Step};
use crate::retry::Who;
use crate::session::action::track::Track;
use crate::session::task::of_task::TaskState;
use crate::session::{Call, Inner, Session};

/// How much of what the model wrote in a reply without a command the user is shown, in
/// characters: a line or two, as the longest question a policy may put.
pub(in crate::session) const WORDS_SHOWN: usize = 200;

/// What an agent's model asks the user.
pub(in crate::session) struct ToUser {
    pub(in crate::session) agent: usize,
    pub(in crate::session) task: u64,
    pub(in crate::session) reply_id: String,
    /// The reply showed the user something before.
    pub(in crate::session) said: bool,
    /// How many actions it sent.
    pub(in crate::session) acts: u32,
    pub(in crate::session) who: Who,
    pub(in crate::session) text: String,
}

impl Session {
    /// The model of an agent asks the user something.
    pub(in crate::session) fn asks(&mut self, ask: ToUser) {
        match self.members.on() {
            true => self.asks_first(ask),
            false => self.asks_user(ask),
        }
    }

    pub(in crate::session) fn asks_user(&mut self, ask: ToUser) {
        if self.rules().goes_on_alone {
            return self.asks_beside(ask);
        }
        self.waits_for_user();
        self.show_question(&ask);
    }

    /// The task goes on once the user has said something: until then it is no time it runs.
    pub(in crate::session) fn waits_for_user(&mut self) {
        let task = self.task.as_mut().expect("the caller saw it");
        task.state = TaskState::WaitingUser;
        task.waiting_since = Some(Instant::now());
    }

    /// The user is asked `ask.text`, with the words of the reply it is from.
    pub(in crate::session) fn show_question(&mut self, ask: &ToUser) {
        let text = ask.text.clone();
        if let Some(task) = self.task.as_mut() {
            task.said.push(text.clone());
        }
        self.send(CoreMessage::Show(Show {
            state: None,
            text: Some(ShowText {
                id: ask.reply_id.clone(),
                text: match ask.said {
                    true => format!("\n{text}").into(),
                    false => text.as_str().into(),
                },
                append: ask.said,
            }),
            cost_usd: None,
        }));
        self.step(ask.task, Step::Ask { text });
    }

    /// The task goes on after a reply without a command: the user is shown what the model wrote,
    /// as what it says with `say` is shown, marked as words in place of a command.
    pub(in crate::session) fn show_words(&mut self, task_id: u64, reply_id: String, words: String) {
        if let Some(task) = self.task.as_mut() {
            task.said.push(words.clone());
        }
        self.step(
            task_id,
            Step::Say {
                text: words.as_str().into(),
                instead: true,
            },
        );
        self.send(CoreMessage::Show(Show {
            state: None,
            text: Some(ShowText {
                id: reply_id,
                text: words.into(),
                append: false,
            }),
            cost_usd: None,
        }));
    }

    pub(in crate::session) fn show_state(&mut self) {
        let state = match self.task.as_ref().map(|task| task.state) {
            // With no task, an instant command is all the session does: a runner waits for it.
            None | Some(TaskState::Ended) if self.instants.busy() => ShowState::Acting,
            None | Some(TaskState::Ended) => ShowState::Idle,
            Some(TaskState::WaitingUser | TaskState::Paused { .. }) => ShowState::WaitingUser,
            Some(TaskState::Watching { .. }) => ShowState::Thinking,
            Some(TaskState::Running) => {
                if self.world.actions.values().any(Track::open) {
                    ShowState::Acting
                } else {
                    ShowState::Thinking
                }
            }
        };
        let state = (self.shown_state != Some(state)).then_some(state);
        let cost_usd = (self.shown_cost != self.cost_usd).then_some(self.cost_usd);
        if state.is_none() && cost_usd.is_none() {
            return;
        }
        if let Some(state) = state {
            self.shown_state = Some(state);
        }
        self.shown_cost = self.cost_usd;
        self.send(CoreMessage::Show(Show {
            state,
            text: None,
            cost_usd,
        }));
    }

    /// Tells the shell a step of task `task`, when it is the session's latest: the steps of an
    /// older one, such as what a reply of it cost that ended late, are not shown any more.
    pub(in crate::session) fn step(&mut self, task: u64, step: Step) {
        let Some(now) = self.task.as_ref().filter(|now| now.id == task) else {
            return self.operation_step(task, step);
        };
        let mut progress = progress::Progress {
            task,
            core_ms: self.ms(Instant::now()),
            phase: now.phase(),
            step: self.without_passwords(step),
            now: None,
        };
        progress.now = self.line.take(&progress).map(Box::new);
        // After what made the step: the Live agent's notes are written with the session's
        // state in hand.
        if self.live_mode.follows() {
            let _ = self.inner.send(Inner::LiveStep(Box::new(progress.clone())));
        }
        // The shell's end is gone only when the session is ending.
        let _ = self.steps.send(progress);
    }

    /// A step of the session's latest task.
    pub(in crate::session) fn step_now(&mut self, step: Step) {
        if let Some(task) = &self.task {
            self.step(task.id, step);
        }
    }

    /// What the user reads for the model of this name, where that is another.
    pub(in crate::session) fn called(&self, name: &str) -> Option<String> {
        let model = self.replaced.model(name)?;
        Some(model.called().to_string()).filter(|called| called != name)
    }

    /// The step of a request of agent `i`.
    pub(in crate::session) fn step_request(
        &mut self,
        i: usize,
        call: &Call,
        kind: RequestKind,
        of: Option<String>,
    ) {
        self.books_asked(i, call.task, &call.model);
        let request = Step::Request {
            reply_id: call.reply_id.clone(),
            agent: self.agents[i].config.name.clone(),
            model: call.model.clone(),
            called: self.called(&call.model),
            kind,
            of,
        };
        self.step(call.task, request);
    }

    /// Text of the session's own, not an agent's, that no step of a task carries.
    pub(in crate::session) fn notice(&mut self, text: Wording) {
        self.own_words("core", text);
    }

    /// A [`Session::notice`] that is for the user alone: the records have `written` in its place.
    pub(in crate::session) fn notice_to_them(&mut self, text: Wording, written: Wording) {
        self.next_notice += 1;
        let [text, written] = [text, written].map(|text| self.words_shown("core", text));
        self.record(json!({"kind": "core", "message": written}));
        self.passes_out(text);
    }

    /// Shows text of the session's own under the id `<kind>-<n>`: `core` for a notice, `core-end`
    /// for the words at a task's end, which its end step carries too.
    pub(in crate::session) fn own_words(&mut self, kind: &str, text: Wording) {
        self.next_notice += 1;
        self.send(self.words_shown(kind, text));
    }

    fn words_shown(&self, kind: &str, text: Wording) -> CoreMessage {
        CoreMessage::Show(Show {
            state: None,
            text: Some(ShowText {
                id: format!("{kind}-{}", self.next_notice),
                text,
                append: false,
            }),
            cost_usd: None,
        })
    }
}
