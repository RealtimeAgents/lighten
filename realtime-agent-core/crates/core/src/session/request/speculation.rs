//! Guessing at what the user is saying with the talk key ([`crate::SpeculateConfig`]): the agent
//! that would act on the words heard so far is asked as if they were the user's text, and its
//! reply waits for that text.

use std::time::Duration;

use ra_model::Event;
use serde_json::json;
use tokio::time::Instant;

use super::requests::{Making, Owner, Reading, Stream};
use super::tell::Token;
use crate::instant;
use crate::retry::Who;
use crate::session::task::breaks::Break;
use crate::session::{Call, Fed, Run, Session, Timer, feed};

/// A request made on the words heard so far. Nothing of its reply runs before it is adopted.
pub(in crate::session) struct Speculation {
    words: String,
    basis: Basis,
    pub(in crate::session) run: Run,
    /// What the request told the agent.
    token: Token,
    /// The actions of the agent's latest reply the request said had no result yet.
    open: Vec<String>,
    /// What its reply cost, once it has ended and the provider said, and whether the task it is of
    /// was there by then to have that on its books.
    cost_usd: Option<f64>,
    booked: bool,
}

/// What a request on the user's words is made on: the task they go to, or that they start one,
/// and how far the agent that would act on them had come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Basis {
    /// The number given last.
    task: u64,
    live: bool,
    agent: usize,
    replies: u64,
}

impl Speculation {
    /// The agent that would act on the words.
    pub(in crate::session) fn agent(&self) -> usize {
        self.basis.agent
    }
}

impl Session {
    /// The shell's words heard so far. Words that change drop the guess made on the old ones.
    pub(in crate::session) fn on_words(&mut self, text: String, now: Instant) {
        let Some(config) = self.config.speculate else {
            return;
        };
        if !self.config.ordinary_input() {
            return;
        }
        if self.words.as_ref().is_some_and(|(words, _)| *words == text) {
            return;
        }
        if let Some(guess) = self.speculation.take() {
            self.drop_speculation(guess, None, "the words changed");
        }
        self.words = Some((text, now));
        self.after(Duration::from_millis(config.stable_ms), Timer::Tick);
    }

    /// Asks the agent that would act on the words heard so far, once they have held still and
    /// that agent is not writing a reply.
    pub(in crate::session) fn speculate(&mut self) {
        let Some(config) = self.config.speculate else {
            return;
        };
        let Some((words, changed)) = &self.words else {
            return;
        };
        if self.speculation.is_some()
            || Instant::now() - *changed < Duration::from_millis(config.stable_ms)
            || self.world.frame.is_none()
            || self.screen_hidden()
            // It goes on with a look at a screen that has not come yet.
            || self.paused()
            || self.over_budget()
            || !self.has_a_round_left()
            // An instant command runs without a model.
            || instant::find(words, &self.config.instant).is_some()
        {
            return;
        }
        let Some(basis) = self.basis() else {
            return;
        };
        let i = basis.agent;
        let agent = &self.agents[i];
        // Nor is a guess asked of a model whose provider wants to be left alone.
        let away = agent.mind.retry.away(Who::Main, self.task_ran());
        if basis.live && (agent.mind.run.is_some() || !away.is_zero()) {
            return;
        }
        let words = words.clone();
        if basis.live {
            self.memories_still();
        } else {
            // As the task that these words start will be told.
            self.earlier
                .keep(self.config.earlier_tasks, self.clock.now());
            // One that cannot be read the task itself says.
            let _ = self.memories_for(&words);
        }
        let (own, _, lasting, token) = self.compose(i, Some(&words));
        let open = match basis.live {
            true => self.open_actions(i),
            false => Vec::new(),
        };
        let (before, model) = (own.before, own.model.name().to_string());
        let sent = self.send_request((i, self.next_run + 1), own, &mut None, false, true);
        let call = self.out(Making {
            owner: Owner::Guess,
            agent: i,
            model,
            most: None,
            basis: self.newest_frame(),
            step: None,
            reply: Reading::Here(sent.reply),
        });
        let call = Call {
            space: sent.space,
            before,
            speculative: true,
            // Words that start a task are that task's: what the guess cost goes to its books.
            task: match &self.task {
                Some(task) if basis.live => task.id,
                _ => basis.task + 1,
            },
            ..call
        };
        let run = self.new_run(call, None, lasting, true);
        self.speculation = Some(Speculation {
            words,
            basis,
            run,
            token,
            open,
            cost_usd: None,
            booked: false,
        });
    }

    /// Whether the guess can be the reply to the user's `text`, or why not. Judged before the
    /// text changes the task.
    pub(in crate::session) fn fits(
        &self,
        guess: &Speculation,
        text: &str,
    ) -> Result<(), &'static str> {
        if words(&guess.words) != words(text) {
            return Err("the text is not the words it was made on");
        }
        let busy = guess.basis.live && self.agents[guess.basis.agent].mind.run.is_some();
        if self.basis() != Some(guess.basis) || busy {
            return Err("the task, or what the agent knew, changed after it was made");
        }
        if guess.run.error.is_some() {
            return Err("its request failed");
        }
        Ok(())
    }

    /// The user's text is the guess's words: its reply is the agent's, and runs.
    pub(in crate::session) fn adopt(&mut self, guess: Speculation, text: &str) {
        self.record(json!({
            "kind": "speculation",
            "event": "adopted",
            "reply_id": guess.run.call.reply_id,
            "words": guess.words,
            "text": text,
        }));
        let Speculation {
            basis,
            mut run,
            token,
            open,
            cost_usd,
            booked,
            ..
        } = guess;
        // Made before the words started a task, perhaps: it is this task's from now on, and the
        // user sees it from here, with what it had done by now.
        run.call.task = self.task.as_ref().map_or(0, |task| task.id);
        if let Some(cost) = cost_usd.filter(|_| !booked) {
            self.has_cost(run.call.task, cost);
        }
        self.adopted(basis.agent, &run, cost_usd);
        // It was made with the screen of the moment the words began.
        self.began_used();
        self.begin(basis.agent, run, token, open);
    }

    /// The guess and the words it waits for, when work is broken off.
    pub(in crate::session) fn guess_break(&mut self, by: Break<'_>) {
        match by {
            Break::Stop { .. } => {
                self.words = None;
                if let Some(guess) = self.speculation.take() {
                    self.no_guess(guess, None, "stopped", Stream::BrokenOff);
                }
            }
            Break::Left => {
                if let Some(guess) = self.speculation.take() {
                    self.requests.unsaid(guess.run.call.id);
                }
            }
            // Whoever has the words judges it by them first (`on_user_text`, `client_says`).
            Break::Words | Break::Heard { .. } | Break::Begins => {}
            // The user goes on speaking: it is judged by what they say (`fits`).
            Break::Pause => {}
            Break::Halt | Break::Ends | Break::Ended | Break::Told => {}
        }
    }

    /// The guess will not be the reply. One still being written is let finish for its cost.
    pub(in crate::session) fn drop_speculation(
        &mut self,
        guess: Speculation,
        text: Option<&str>,
        why: &str,
    ) {
        self.no_guess(guess, text, why, Stream::RunsOn);
    }

    fn no_guess(&mut self, guess: Speculation, text: Option<&str>, why: &str, stream: Stream) {
        let mut record = json!({
            "kind": "speculation",
            "event": "dropped",
            "reply_id": guess.run.call.reply_id,
            "words": guess.words,
            "why": why,
        });
        if let Some(text) = text {
            record["text"] = json!(text);
        }
        self.record(record);
        if !guess.run.ended {
            let more = self.read_until(&guess.run, Instant::now());
            self.cut(&guess.run.call, stream, None, more);
        }
    }

    /// The guess whose request is `id`: the one on the words heard so far, or the one that was
    /// right and waits.
    fn guess(&self, id: u64) -> &Speculation {
        let waits = self.members.guess.as_ref().map(|(guess, ..)| guess);
        let mut guesses = self.speculation.iter().chain(waits);
        let guess = guesses.find(|guess| guess.run.call.id == id);
        guess.expect("it is out")
    }

    fn guess_mut(&mut self, id: u64) -> &mut Speculation {
        let waits = self.members.guess.as_mut().map(|(guess, ..)| guess);
        let mut guesses = self.speculation.iter_mut().chain(waits);
        let guess = guesses.find(|guess| guess.run.call.id == id);
        guess.expect("it is out")
    }

    /// A piece of the reply to the guess `id`: kept, not run.
    pub(super) fn on_guess(&mut self, id: u64, item: Option<Result<Event, ra_model::Error>>) {
        let Fed::Ended(end) = feed(&mut self.guess_mut(id).run, item) else {
            return;
        };
        let run = &self.guess(id).run;
        let (call, more) = (run.call.clone(), self.wrote(run));
        self.over(&call, end, more, |session, cost_usd| {
            let task = session.task.as_ref().map(|task| task.id);
            let guess = session.guess_mut(id);
            guess.cost_usd = cost_usd;
            guess.booked = task == Some(call.task);
        });
    }

    /// `None` when only the code of a team can say who gets the words.
    fn basis(&self) -> Option<Basis> {
        let live = self.live();
        let agent = if live {
            let gets = |i: &usize| self.acts_now(*i) && self.members.keeps_at(*i);
            Some(self.actor).filter(gets)?
        } else if self.members.on() {
            let begins = self.members.begins()?;
            let mut agents = self.agents.iter();
            agents.position(|agent| agent.config.name == begins)?
        } else {
            self.first_actor
        };
        // A team is asked once the words are there.
        if self.thinks(agent) {
            return None;
        }
        Some(Basis {
            task: self.next_task,
            live,
            agent,
            replies: if live { self.agents[agent].replies } else { 0 },
        })
    }
}

/// A text's words, as two transcripts of one utterance are compared: in lower case, punctuation
/// and spacing aside. A speech engine writes "Open the door." in the end for the "open the door"
/// it had so far.
fn words(text: &str) -> String {
    let spaced: String = text
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    instant::normalize(&spaced)
}
