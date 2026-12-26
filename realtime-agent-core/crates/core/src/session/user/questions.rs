//! What the user is asked on the card, and answers there: [`Session::puts_to_the_user`] is the one
//! way in, whoever asks. Here a question has its number and its turn, is shown, has its time, and is
//! taken back or answered. Its owner says what it is about ([`About`]) and has one function for the
//! user's word, in which silence is one too. It knows no number and no time.
//!
//! - A question that something waits for has a turn: one after the other they are shown, once the
//!   mouse and the keyboard are the user's ([`Session::gives_way_for_a_question`]), and the agents
//!   leave both alone until it is answered or its time is up. That begins when the user sees it, and
//!   anew when something was before it: another question, or a pause.
//! - Any other is shown at once, beside whatever goes on, and stands until the next task begins.
//!
//! Something else, and not here: the question before an action, which is the gate's (`crates/gate`,
//! `stands.rs`), and Continue or End of a pause (`pause.rs`). What an agent asks in words has no
//! button, no number and no turn: the user's next words are the answer to all of it
//! ([`Task::asks_in_words`], `keep_going.rs`).

use std::time::Duration;

use ra_policy::shelf::Told;
use ra_protocol::{
    About as Facts, Asker, Confirm, ConfirmationState, CoreMessage, PolicyAnswer, PolicyAnswered,
    Question as Asked, QuestionAnswer, QuestionAnswered, QuestionFolder, QuestionOver,
};
use ra_words::Wording;
use serde_json::json;
use tokio::time::Instant;

use crate::progress::{PolicyWord, Step};
use crate::session::members::jobs;
use crate::session::task::breaks::Break;
use crate::session::task::memory;
use crate::session::{Session, Task, Timer, Track};

/// Whose question it is, with all that is shown of it and that its owner needs with the answer.
pub(in crate::session) enum About {
    /// Work for a command-line agent, or what such an agent asks (`jobs.rs`). Silence is a no.
    Job {
        job: u64,
        asks: jobs::Asks,
        text: Wording,
        /// Where it is to work, of one that has not begun: the user may say another.
        folder: Option<String>,
        /// The same as facts, where whoever asks knows them.
        facts: Option<Box<Facts>>,
    },
    /// Whether a policy is written for this agent (`policy/questions.rs`). Silence is a yes.
    PolicyWrite {
        agent: usize,
        /// What it is to do.
        text: String,
        /// The kept one that is offered, and its number for the agent.
        kept: Option<(u64, Box<Told>)>,
    },
    /// Whether the policy of this name is kept, that is over. Without an answer it waits.
    PolicyKeep {
        task: u64,
        name: String,
        policy: Box<Told>,
        before: Option<Box<Told>>,
    },
    /// Something of the user's memory (`memory.rs`).
    Memory { task: u64, what: memory::Shown },
}

/// The questions that are out, or wait for their turn.
#[derive(Default)]
pub(in crate::session) struct Questions {
    /// The next one first.
    all: Vec<Question>,
    /// The number of the last one that was shown: no other in the session has it.
    last: u64,
}

struct Question {
    about: About,
    /// How long the mouse and the keyboard are the user's for it; `None` for one without a turn.
    waits: Option<Duration>,
    /// Its number, once it was shown.
    number: Option<u64>,
    /// Since when the user sees it.
    seen: Option<Instant>,
}

impl Question {
    fn is_a_job_s(&self) -> bool {
        matches!(self.about, About::Job { .. })
    }

    /// The step that says how one of a job's stands, once it was shown.
    fn of_a_job(&self, state: ConfirmationState, timeout_ms: Option<u32>) -> Option<Step> {
        let About::Job { text, facts, .. } = &self.about else {
            return None;
        };
        Some(Step::Confirm {
            action_id: id(self.number?),
            state,
            by: Asker::Model,
            text: text.clone(),
            timeout_ms,
            about: facts.clone(),
        })
    }

    fn is_to_keep(&self) -> bool {
        matches!(self.about, About::PolicyKeep { .. })
    }
}

impl Questions {
    /// Whether one that `which` says has a turn, or waits for it.
    pub(in crate::session) fn has_a_turn(&self, which: impl Fn(&About) -> bool) -> bool {
        let mut all = self.all.iter();
        all.any(|one| one.waits.is_some() && which(&one.about))
    }
}

impl Session {
    // ---- for whoever asks ----

    /// Asks the user, once it is its turn.
    pub(in crate::session) fn puts_to_the_user(&mut self, about: About) {
        let question = Question {
            waits: self.waits_for(&about),
            about,
            number: None,
            seen: None,
        };
        let all = &mut self.questions.all;
        if question.is_to_keep() {
            // The card has room for one.
            all.retain(|one| !one.is_to_keep());
        }
        // Nobody needs that answer to go on: it comes after the others.
        let last = all.iter().position(Question::is_to_keep);
        let at = last.unwrap_or(all.len());
        let beside = question.waits.is_none();
        all.insert(at, question);
        if beside {
            self.shows_question(at);
        }
    }

    /// How long the agents wait for the user.
    fn waits_for(&self, about: &About) -> Option<Duration> {
        let policy = self.config.policy.as_ref();
        let ask_s = policy.map(|policy| Duration::from_secs_f64(policy.ask_s));
        match about {
            About::Job { .. } => Some(Duration::from_millis(self.config.confirm_timeout_ms.into())),
            About::PolicyWrite { .. } => ask_s,
            // A client's task does not stand still for the user.
            About::PolicyKeep { .. } => {
                ask_s.filter(|_| self.task.as_ref().is_some_and(|task| !task.by_client))
            }
            About::Memory { .. } => None,
        }
    }

    /// Takes back those that `which` says: what they were about is over. Returns whether the user had
    /// seen one of them.
    pub(in crate::session) fn take_back_questions(
        &mut self,
        which: impl Fn(&About) -> bool,
    ) -> bool {
        let which = |one: &mut Question| which(&one.about);
        let back: Vec<Question> = self.questions.all.extract_if(.., which).collect();
        for question in &back {
            self.takes_off(question);
        }
        back.iter().any(|question| question.number.is_some())
    }

    // ---- for the agents ----

    /// The question for which the agents leave the mouse and the keyboard to the user now, if there is
    /// one: reaching for an answer is no taking over. It is the one whose turn it is. What they did
    /// before comes to its end first.
    pub(in crate::session) fn gives_way_for_a_question(&self) -> Option<&About> {
        self.whose_turn().map(|at| &self.questions.all[at].about)
    }

    fn whose_turn(&self) -> Option<usize> {
        if !self.live() || self.world.actions.values().any(Track::open) {
            return None;
        }
        let at_rest = |i: usize| self.agents[i].mind.run.is_none();
        let mut all = self.questions.all.iter();
        all.position(|one| {
            one.waits.is_some()
                && match one.about {
                    // It is not asked while a policy needs them.
                    About::Job { .. } => at_rest(self.actor) && !self.policy_acts(),
                    About::PolicyWrite { agent, .. } => at_rest(agent),
                    About::PolicyKeep { .. } | About::Memory { .. } => true,
                }
        })
    }

    /// Whether agent `i` is not asked before the user has answered.
    pub(in crate::session) fn waits_for_an_answer(&self, i: usize) -> bool {
        self.questions.has_a_turn(|about| match about {
            About::Job { .. } => self.acts_now(i) && !self.policy_acts(),
            About::PolicyWrite { agent, .. } => *agent == i,
            About::PolicyKeep { .. } | About::Memory { .. } => false,
        })
    }

    // ---- shown, out of time, over ----

    /// Ends the question whose time is up, and shows the one whose turn it is once the mouse and the
    /// keyboard are the user's.
    pub(in crate::session) fn questions_in_turn(&mut self) {
        let now = Instant::now();
        if !self.live() {
            // What is still asked after the task's end stands as long as the user likes.
            for at in 0..self.questions.all.len() {
                let question = &mut self.questions.all[at];
                if question.waits.take().is_some() && question.number.is_none() {
                    self.shows_question(at);
                }
            }
            return;
        }
        // Of a job's the shell says so: it has the gate's questions on the same place, and counts from
        // when it shows each.
        let is_up = |one: &Question| {
            let time = one.seen.zip(one.waits).filter(|_| !one.is_a_job_s());
            time.is_some_and(|(seen, waits)| now >= seen + waits)
        };
        if let Some(at) = self.questions.all.iter().position(is_up) {
            self.out_of_time(at);
        }
        if self.paused() || !self.right_is_unused() {
            return;
        }
        let Some(at) = self.whose_turn() else {
            return;
        };
        let all = &mut self.questions.all;
        if all[at].seen.is_some() {
            return;
        }
        // The card has one at a time.
        for question in all.iter_mut() {
            question.seen = None;
        }
        let question = &mut all[at];
        question.seen = Some(now);
        let waits = question.waits.filter(|_| !question.is_a_job_s());
        if question.number.is_none() {
            self.shows_question(at);
        }
        if let Some(waits) = waits {
            self.after(waits, Timer::Tick);
        }
    }

    fn shows_question(&mut self, at: usize) {
        self.questions.last += 1;
        let number = self.questions.last;
        let question = &mut self.questions.all[at];
        question.number = Some(number);
        let question = &self.questions.all[at];
        let timeout_ms = question.waits.map(|time| time.as_millis() as u64);
        match &question.about {
            About::Job {
                text,
                folder,
                facts,
                ..
            } => {
                let timeout_ms = timeout_ms.expect("it has a turn") as u32;
                self.send(CoreMessage::Question(Asked {
                    question_id: id(number),
                    confirm: Confirm {
                        text: text.clone(),
                        timeout_ms,
                        about: facts.clone(),
                        folder: folder.clone(),
                    },
                }));
                let shown = question.of_a_job(ConfirmationState::Shown, Some(timeout_ms));
                self.step_now(shown.expect("it is one"));
            }
            About::PolicyWrite { text, kept, .. } => {
                let step = Step::PolicyAsk {
                    question: number,
                    text: text.clone(),
                    kept: kept.as_ref().map(|(_, kept)| kept.clone()),
                    timeout_ms: timeout_ms.expect("it has a turn"),
                };
                self.policy_question(self.task.as_ref().map_or(0, |task| task.id), step);
            }
            About::PolicyKeep {
                task,
                name,
                policy,
                before,
            } => {
                let step = Step::PolicyKeep {
                    question: number,
                    name: name.clone(),
                    policy: policy.clone(),
                    before: before.clone(),
                    timeout_ms,
                };
                self.policy_question(*task, step);
            }
            About::Memory { task, what } => {
                let (event, text) = what.on_the_card();
                let step = Step::Memory {
                    event,
                    question: number,
                    text,
                };
                self.step(*task, step);
            }
        }
    }

    /// Nobody has said anything to it.
    fn out_of_time(&mut self, at: usize) {
        let question = &mut self.questions.all[at];
        if let About::PolicyKeep { task, .. } = question.about {
            // It stays on the card, and the agents go on beside it.
            question.waits = None;
            let question = question.number.expect("the user saw it");
            return self.policy_question(task, Step::PolicyWaits { question });
        }
        let question = self.questions.all.remove(at);
        self.goes_to_its_owner(question, PolicyWord::NoAnswer);
    }

    /// It is asked no more.
    fn takes_off(&mut self, question: &Question) {
        let Some(number) = question.number else {
            return;
        };
        if let Some(over) = question.of_a_job(ConfirmationState::Withdrawn, None) {
            let question_id = id(number);
            self.send(CoreMessage::QuestionOver(QuestionOver { question_id }));
            self.step_now(over);
        } else {
            self.ends(question, PolicyWord::Withdrawn);
        }
    }

    /// The questions, when work is broken off.
    pub(in crate::session) fn questions_break(&mut self, by: Break<'_>) {
        match by {
            // The card is the next task's.
            Break::Begins => {
                self.take_back_questions(|_| true);
            }
            // The pause is before them. They come again when the task goes on, and a job's, which is the
            // shell's to show, as a new one.
            Break::Pause => {
                let mut all = std::mem::take(&mut self.questions.all);
                for question in &mut all {
                    question.seen = None;
                    if question.is_a_job_s() {
                        self.takes_off(question);
                        question.number = None;
                    }
                }
                self.questions.all = all;
            }
            // The jobs end too.
            Break::Ended | Break::Left => {
                self.take_back_questions(|about| matches!(about, About::Job { .. }));
            }
            // Whether a policy is written goes with what was asked for (`policy_break`).
            Break::Words | Break::Heard { .. } | Break::Stop { .. } => {}
            // What there still is ends with the task, or outlasts it.
            Break::Halt | Break::Ends | Break::Told => {}
        }
    }

    // ---- the user's word ----

    /// One that was taken back may be answered all the same: that does nothing.
    pub(in crate::session) fn on_question_answered(&mut self, answered: QuestionAnswered) {
        let is = |one: &Question| one.number.is_some_and(|n| id(n) == answered.question_id);
        let Some(at) = self.questions.all.iter().position(is) else {
            return;
        };
        let question = self.questions.all.remove(at);
        let state = match answered.answer {
            QuestionAnswer::Yes => ConfirmationState::Yes,
            QuestionAnswer::No => ConfirmationState::No,
            QuestionAnswer::TimedOut => ConfirmationState::TimedOut,
        };
        if let Some(answered) = question.of_a_job(state, None) {
            self.step_now(answered);
        }
        if let About::Job {
            job, asks, text, ..
        } = question.about
        {
            self.job_answered(job, asks, &text, answered.answer);
        }
    }

    /// The shell took a question of a job's off the screen for the user to look for a folder. Nothing is
    /// answered with it. One that was taken back meanwhile is asked no more.
    pub(in crate::session) fn on_question_folder(&mut self, chosen: QuestionFolder) {
        let mut all = self.questions.all.iter();
        let is = |one: &&Question| one.number.is_some_and(|n| id(n) == chosen.question_id);
        if let Some(About::Job { job, .. }) = all.find(is).map(|one| &one.about) {
            self.job_goes_to(*job, chosen.folder);
        }
    }

    /// The same, but whether a policy is kept counts whenever it is said, and whichever session asked:
    /// it is known by its name.
    pub(in crate::session) fn on_policy_answered(&mut self, answered: PolicyAnswered) {
        let PolicyAnswered {
            question,
            answer,
            policy,
        } = answered;
        let word = PolicyWord::Said(answer);
        // Another session's may have the number of one that is here.
        let is = |one: &Question| {
            one.number == Some(question)
                && match &one.about {
                    About::PolicyKeep { name, .. } => policy.as_ref().is_none_or(|it| it == name),
                    About::PolicyWrite { .. } | About::Memory { .. } => policy.is_none(),
                    About::Job { .. } => false,
                }
        };
        if let Some(at) = self.questions.all.iter().position(is) {
            let question = self.questions.all.remove(at);
            return self.goes_to_its_owner(question, word);
        }
        if let (Some(name), PolicyAnswer::Keep | PolicyAnswer::Drop) = (policy, answer) {
            // Of no task that is here.
            let answered = Step::PolicyAnswered {
                question,
                answer: word,
            };
            self.policy_question(0, answered);
            self.policy_decided(&name, answer == PolicyAnswer::Keep);
        }
    }

    /// With the user's word on it, or that there is none.
    fn goes_to_its_owner(&mut self, question: Question, word: PolicyWord) {
        self.ends(&question, word);
        match question.about {
            About::PolicyWrite { agent, kept, .. } => {
                self.policy_written_or_not(agent, kept.map(|(number, _)| number), word);
            }
            About::PolicyKeep { name, .. } => {
                self.policy_decided(&name, word == PolicyWord::Said(PolicyAnswer::Keep));
            }
            About::Memory { what, .. } => self.memory_answered(what, word),
            // Its answer is an action's (`on_question_answered`).
            About::Job { .. } => {}
        }
    }

    // ---- what the card is told ----

    /// One about a policy or the memory is over, as `answer` says.
    fn ends(&mut self, question: &Question, answer: PolicyWord) {
        let number = question.number.expect("it was shown");
        let step = Step::PolicyAnswered {
            question: number,
            answer,
        };
        match question.about {
            About::Memory { task, .. } => self.step(
                task,
                Step::MemoryOver {
                    question: number,
                    answer,
                },
            ),
            About::PolicyKeep { task, .. } => self.policy_question(task, step),
            _ => self.policy_question(self.task.as_ref().map_or(0, |task| task.id), step),
        }
    }

    /// What is asked about policies is in the records too.
    fn policy_question(&mut self, task: u64, step: Step) {
        let mut record = json!(step);
        record["kind"] = json!("policy_question");
        self.record(record);
        self.step(task, step);
    }
}

/// A job's question goes by this in the shell, which has an action's by the action's.
fn id(number: u64) -> String {
    format!("q{number}")
}

impl Task {
    /// The user is asked this in words, and a persistent task goes on beside it. They have the whole
    /// time to answer from now on, however long ago something was done last.
    pub(in crate::session) fn asks_in_words(&mut self, text: String) {
        self.questions.push(text);
        self.idle_since = Instant::now();
    }
}
