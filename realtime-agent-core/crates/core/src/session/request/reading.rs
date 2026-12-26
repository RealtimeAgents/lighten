//! A reply as it comes: its pieces are put together to lines ([`Session::drain`]), each line is done as soon
//! as it is whole ([`Session::line`]), and once the reply is over it is seen what it was
//! ([`Session::finish`]). A reply that nobody wants any more is cut ([`Session::interrupt`]).

use std::collections::VecDeque;

use ra_commands::{Command, Family, Line, Lines, Where, lines_of, parse, what_is};
use ra_model::{Event, Observation};
use ra_protocol::{
    Action, Cancel, CancelTarget, CoreMessage, Epoch, FrameId, Geometry, Micros, Show, ShowText,
};
use ra_words::{Wording, say};
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::cx::Work;
use crate::locate::Want;
use crate::member::{Did, Done};
use crate::progress::{CutReason, RightMoved, Step};
use crate::retry::{Trouble, Who};
use crate::session::request::asking::{Exchange, Hedge};
use crate::session::request::requests::Stream;
use crate::session::request::tell::Whom;
use crate::session::screen::looks::{Look, Wanted};
use crate::session::task::breaks::Break;
use crate::session::task::of_task::{TaskState, When};
use crate::session::user::shows::{ToUser, WORDS_SHOWN};
use crate::session::{Call, Session, Timer, action, members, request, screen, task, unended};
use crate::{TaskPhase, prompt};

/// How much of a reply's text its record keeps, in characters: some eight times a reply of the
/// default 300 tokens. A longer text is cut there, and its record says so.
pub(in crate::session) const REPLY_TEXT_KEPT: usize = 8_000;

/// What a reply ends its task with: the text of its `done` or `fail`, and of the lines after.
pub(in crate::session) struct Answer {
    pub(in crate::session) fail: bool,
    pub(in crate::session) text: String,
}

pub(in crate::session) struct Run {
    /// The request whose reply is read.
    pub(in crate::session) call: Call,
    /// Until its timer goes off.
    pub(in crate::session) hedge: Option<Hedge>,
    /// The hedge, sent, while neither reply has begun.
    pub(in crate::session) rival: Option<Call>,
    /// `call` won a race with a hedge.
    pub(in crate::session) won: bool,
    /// The request went to the agent's backup model in place of its own, which is away.
    pub(in crate::session) backup: bool,
    pub(in crate::session) basis: FrameId,
    /// The model never saw a frame used to verify an earlier line in this reply.
    pub(in crate::session) proposed_on: FrameId,
    /// The time of the controls' numbers in its request ([`Numbers::now`]).
    pub(in crate::session) numbers: u64,
    /// Where the basis frame's image sits on the desktop.
    pub(in crate::session) geometry: Geometry,
    /// The front window the basis frame shows.
    pub(in crate::session) screen: action::effect::Screen,
    pub(in crate::session) frame_captured_us: Micros,
    pub(in crate::session) frame_sent_us: Micros,
    pub(in crate::session) frame_received: Instant,
    /// The lasting part of the request's text.
    pub(in crate::session) user_text: String,
    /// The reply's text as it came, for its record: its first [`REPLY_TEXT_KEPT`] characters,
    /// and whether there was more.
    pub(in crate::session) text: String,
    pub(in crate::session) text_cut: bool,
    /// `None` once the stream is over.
    pub(in crate::session) lines: Option<Lines>,
    /// Complete lines not read yet, with when each arrived, and the click of `type #5 "Search"
    /// TEXT` with that whole line.
    pub(in crate::session) backlog: VecDeque<(String, Instant, Option<String>)>,
    /// The `done` or `fail` this reply wrote, with the lines that came after it: an answer may
    /// take several lines, and it is given when the reply has ended.
    pub(in crate::session) answer: Option<Answer>,
    /// The lines read as commands, for the history.
    pub(in crate::session) read: Vec<String>,
    pub(in crate::session) cmds: Vec<Cmd>,
    pub(in crate::session) acts: u32,
    /// What it asked to see.
    pub(in crate::session) looks: Vec<Look>,
    /// The question of a `confirm`, until the action after it.
    pub(in crate::session) confirm: Option<String>,
    pub(in crate::session) said: bool,
    /// What this reply showed the user with `say`, in order: part of the answer when the reply
    /// goes on to end the task.
    pub(in crate::session) says: Vec<String>,
    pub(in crate::session) first_byte: Option<Instant>,
    pub(in crate::session) first_text: Option<Instant>,
    /// The stream is over: it ended, or failed.
    pub(in crate::session) ended: bool,
    pub(in crate::session) error: Option<ra_model::Error>,
    /// Why reading stopped before the reply's end.
    pub(in crate::session) stopped: Option<Cut>,
    /// Whether the request was made for the agent as the one that acts. A reply asked for as a
    /// helper stays a helper's, whatever the agent has become since.
    pub(in crate::session) acting: bool,
    /// Whether the agent was asked as one that works at the task: its reply is a round of it
    /// (`limits.rs`).
    pub(in crate::session) decides: bool,
    /// The reply moved the task on: an action, a question, a hand-over or an end.
    pub(in crate::session) progress: bool,
    /// One of its `remember` lines kept a note the task did not have, or its `recent` showed
    /// frames the agent had not seen: it moved on what the agent knows, not the screen.
    pub(in crate::session) noted: bool,
    /// One of its `item` lines changed the task's list.
    pub(in crate::session) listed: bool,
    /// The provider cut the reply short: its unfinished last line is not a command.
    pub(in crate::session) truncated: bool,
    /// The reply took all the tokens it may.
    pub(in crate::session) used_up: bool,
    /// The check sent beside it, until it answers, by the id of its question.
    pub(in crate::session) check: Option<u64>,
    /// Its actions wait for an epoch after this one: the shell voids the epoch the user's words
    /// arrived under, and an action sent under it would be refused.
    pub(in crate::session) after_epoch: Option<Epoch>,
    /// Where the action of the line being read lands, by the line: once known, or while the
    /// shell or the pointing model is asked (`locate.rs`).
    pub(in crate::session) located: Option<(String, action::locate::Locate)>,
    /// Why the target of the line read last was not found.
    pub(in crate::session) missed: Option<Box<crate::locate::Missed>>,
    /// The control of the line being read, while it is brought into view (`reveal.rs`).
    pub(in crate::session) revealing: Option<action::reveal::Revealing>,
    /// It wrote a `watch ... for`, or is what one prepared (`awaited.rs`).
    pub(in crate::session) awaited: Option<task::awaited::Awaited>,
    /// How far the steps about the line being read have come (`act.rs`).
    pub(in crate::session) on_line: action::act::OnLine,
    /// The next line waits until it is known what came of its last action.
    pub(in crate::session) awaits_effect: bool,
    /// The text it is writing is being typed (`typing.rs`): the next line to come is its whole
    /// line.
    pub(in crate::session) typing: Option<request::typing::Typing>,
    /// The work its actions are void with, where nothing else drops them (`live/act.rs`).
    pub(in crate::session) work: Option<Work>,
    /// It is no reply of a model: a team thinks up its lines (`think.rs`).
    pub(in crate::session) thinks: Option<Box<members::think::Lines>>,
}

impl Run {
    /// The model its reply is from.
    pub(in crate::session) fn who(&self) -> Who {
        match self.backup || self.call.hedge_of.is_some() {
            true => Who::Backup,
            false => Who::Main,
        }
    }
}

/// What a piece of a reply did to it.
pub(in crate::session) enum Fed {
    More,
    /// The piece ended the reply: with its end and usage, or failed.
    Ended(Result<End, ra_model::Error>),
}

pub(in crate::session) type End = (Instant, ra_model::Stop, Option<ra_model::Usage>);

pub(in crate::session) struct Cmd {
    pub(in crate::session) line: String,
    pub(in crate::session) what: What,
}

#[derive(Clone)]
pub(in crate::session) enum What {
    /// An action, by its id.
    Action(String),
    /// A command that is not an action, carried out.
    Fine,
    /// An item for the task's list that is on it already, by its number there.
    Listed(usize),
    /// A command that could not be carried out.
    Bad(String),
    /// It asks to see something.
    Look(Look),
    /// Not a command.
    Prose,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::session) enum Cut {
    /// A line started like a command and was not one.
    Parse,
    /// The most actions a reply may run.
    Limit,
    /// One of the reply's actions was not run.
    NotRun,
    /// The user said something new.
    Steered,
    /// The right to act was lost.
    Lost,
    /// The task has used up what it may, and nobody stops it but that: its end follows, and the request is
    /// cancelled as when the right was lost.
    Over,
    /// `ask`, `handover`, `done` and `fail` end a reply themselves.
    Ended,
    /// The screen changed a lot, and not by the agent's own actions, while it was written.
    Changed,
    /// The team the agent works in took it back: the right to act went to another, there are other
    /// instructions, or the work it was for is over.
    Taken,
}

pub(in crate::session) struct Last {
    pub(in crate::session) reply_id: String,
    /// The model it is from.
    pub(in crate::session) who: Who,
    pub(in crate::session) cmds: Vec<Cmd>,
    pub(in crate::session) cut: Option<Cut>,
    /// It moved on what the agent knows ([`Run::noted`]).
    pub(in crate::session) noted: bool,
    /// It was no reply, but the commands of a `watch ... for` (`awaited.rs`).
    pub(in crate::session) prepared: bool,
    pub(in crate::session) ended: Instant,
    /// It is known whether anything came of it, and counted ([`Session::weigh`]).
    pub(in crate::session) weighed: bool,
    /// Whether a request has told the agent what became of it.
    pub(in crate::session) reported: bool,
    /// Whether the members it works for have been told ([`Did::Round`]).
    pub(in crate::session) told: bool,
}

#[derive(Clone, Copy)]
pub(in crate::session) enum Flow {
    Continue,
    /// The line cannot run yet: the right to act has not been granted.
    Blocked,
    Stop(Cut),
}

impl Session {
    /// A piece of the reply to the request `id`: the one agent `i` is read, or the one it races
    /// with.
    pub(in crate::session) fn on_reply(
        &mut self,
        i: usize,
        id: u64,
        item: Option<Result<Event, ra_model::Error>>,
    ) {
        let reads = "a reply that is out is read";
        let run = self.agents[i].mind.run.as_ref().expect(reads);
        if run.rival.is_some() && !matches!(item, Some(Ok(Event::Sent { .. }))) {
            let failure = match &item {
                Some(Ok(_)) => None,
                Some(Err(error)) => Some(error.clone()),
                None => Some(unended()),
            };
            let failed = failure.is_some();
            self.settle_race(i, id, failure);
            if failed {
                return;
            }
        }
        let run = self.agents[i].mind.run.as_mut().expect(reads);
        if let Some(rival) = run.rival.as_mut().filter(|rival| rival.id == id) {
            if let Some(Ok(Event::Sent { at })) = item {
                rival.sent = Some(at);
            }
            return;
        }
        let had_text = run.first_text.is_some();
        let fed = feed(run, item);
        if !had_text && run.first_text.is_some() {
            let (task, reply_id) = (run.call.task, run.call.reply_id.clone());
            self.step(task, Step::FirstText { reply_id });
        }
        if let Fed::Ended(end) = fed {
            let run = self.agents[i].mind.run.as_ref().expect(reads);
            let (call, more) = (run.call.clone(), self.wrote(run));
            self.over(&call, end, more, |_, _| {});
        }
    }

    /// Ends the race between an agent's request and the same sent to its backup model: the stream
    /// `id` has sent more than `Sent`. It wins, and the other is cancelled, unless what it sent is
    /// a failure: then it drops out, and the other is read.
    fn settle_race(&mut self, i: usize, id: u64, failure: Option<ra_model::Error>) {
        let run = self.agents[i].mind.run.as_mut().expect("the caller saw it");
        let rival = run.rival.take().expect("the caller saw it");
        let loser = if (rival.id == id) == failure.is_none() {
            std::mem::replace(&mut run.call, rival)
        } else {
            rival
        };
        run.won = true;
        let more = json!({"race": "lost"});
        let (who, why) = match loser.hedge_of {
            Some(_) => (Who::Backup, CutReason::PrimaryWon),
            None => {
                self.requests.passes(loser.id, run.call.id);
                (Who::Main, CutReason::BackupWon)
            }
        };
        let Some(error) = failure else {
            // Its cost stays unknown, as a reply's the user cut in on.
            return self.cut(&loser, Stream::BrokenOff, Some(why), more);
        };
        self.over(&loser, Err(error.clone()), more, |_, _| {});
        self.leave_alone(i, who, &error);
        if who == Who::Main && i == self.actor {
            self.own_model_fails(i, &error);
        }
    }

    /// Adds a reply's end to its record, and what it cost to the session's. Returns the cost,
    /// when the provider said.
    pub(in crate::session) fn book(&mut self, record: &mut Value, end: End) -> Option<f64> {
        let (at, stop, usage) = end;
        record["end_core_ms"] = json!(self.ms(at));
        record["stop"] = json!(format!("{stop:?}").to_lowercase());
        let usage = usage?;
        record["input_tokens"] = json!(usage.input_tokens);
        record["cached_input_tokens"] = json!(usage.cached_input_tokens);
        record["output_tokens"] = json!(usage.output_tokens);
        record["cost_usd"] = json!(usage.cost_usd);
        if let Some(cost) = usage.cost_usd {
            self.costs(cost);
            self.books_spent(record, cost);
            if let Some(task) = record["task"].as_u64() {
                self.has_cost(task, cost);
            }
        }
        usage.cost_usd
    }

    /// Reads the lines of the agent's reply that have arrived.
    pub(in crate::session) fn drain(&mut self, i: usize) {
        let Some(mut run) = self.agents[i].mind.run.take() else {
            return;
        };
        while run.stopped.is_none() {
            if self
                .desk
                .follow
                .as_ref()
                .is_some_and(|f| f.owner == run.call.reply_id)
            {
                self.agents[i].mind.run = Some(run);
                return;
            }
            let Some((line, at, whole)) = run.backlog.pop_front() else {
                if self.type_on(i, &mut run) {
                    continue;
                }
                break;
            };
            if run.typing.is_some() {
                if let Flow::Stop(cut) = self.typed_all(i, &mut run, &line, at) {
                    run.stopped = Some(cut);
                }
                continue;
            }
            // After `done` or `fail` nothing is a command: the lines are the rest of the answer.
            // A code-fence line is no more part of it than it is a command.
            if let Some(answer) = run.answer.as_mut() {
                if !line.trim_start().starts_with("```") {
                    answer.text.push('\n');
                    answer.text.push_str(&line);
                }
                run.read.push(line);
                continue;
            }
            if run.prepares(&line, whole.as_deref(), self.config.persistent_watches > 1) {
                continue;
            }
            if self.awaits_effect(&mut run) || self.holds_back(i, &run) {
                run.backlog.push_front((line, at, whole));
                break;
            }
            if run.stopped.is_some() {
                break;
            }
            let no_text = whole.as_deref().and_then(|line| {
                let why = self.world.numbers.no_text(line)?;
                Some((line, why))
            });
            let flow = match no_text {
                Some((line, why)) => {
                    self.done(&mut run, line, What::Bad(why), Flow::Stop(Cut::NotRun))
                }
                None => {
                    // The click before a text: what the box holds by now says which one.
                    let click = whole.as_deref();
                    let click =
                        click.map(|whole| self.world.numbers.lines_of(whole).swap_remove(0));
                    self.line(i, &mut run, click.as_ref().unwrap_or(&line), at)
                }
            };
            let flow = match run.thinks {
                Some(_) => self.flow_of(&mut run, flow),
                None => flow,
            };
            match flow {
                Flow::Continue => {}
                Flow::Blocked => {
                    run.backlog.push_front((line, at, whole));
                    break;
                }
                Flow::Stop(cut) => run.stopped = Some(cut),
            }
        }
        if run.thinks.is_some() {
            self.line_went(i, &mut run);
        }
        if run.stopped.is_none()
            && run.ended
            && run.backlog.is_empty()
            && let Some(answer) = run.answer.take()
        {
            self.answer(i, &run, answer);
            // Words alone move a persistent task on as little as an ordinary one.
            run.progress &= !self.rules().tries_again;
            run.stopped = Some(Cut::Ended);
        }
        if run.stopped.is_none() && run.ended && run.backlog.is_empty() {
            let from = run.cmds.len();
            self.await_it(&mut run);
            if run.thinks.is_some() {
                self.has_come(i, &run.cmds[from..]);
            }
        }
        if run.stopped.is_some() || (run.ended && run.backlog.is_empty()) {
            self.finish(i, run);
        } else {
            self.agents[i].mind.run = Some(run);
        }
    }

    pub(in crate::session) fn line(
        &mut self,
        i: usize,
        run: &mut Run,
        line: &str,
        at: Instant,
    ) -> Flow {
        if let Some(own) = self.own_look(line) {
            return self.looks_at_more(i, run, line, own);
        }
        match what_is(line, Where::Reply, |family| self.has(family)) {
            Line::Nothing => return Flow::Continue,
            // Prose: models write a sentence before their commands however they are told. It is
            // left out, counted, and reported back. A team writes none, and hears what is wrong.
            Line::Prose if !run.lands_as_given() => {
                run.cmds.push(Cmd {
                    line: line.to_string(),
                    what: What::Prose,
                });
                return Flow::Continue;
            }
            Line::NotHere(_, why) => {
                return self.done(run, line, What::Bad(why), Flow::Stop(Cut::Parse));
            }
            Line::Command(Family::List) => return self.item(i, run, line),
            Line::Command(Family::Jobs) => return self.job_line(i, run, line),
            Line::Command(Family::Memory) => return self.memory_line(i, run, line),
            Line::Command(Family::Page) => return self.page_line(i, run, line),
            Line::Command(Family::Watch) => return self.watch(i, run, line),
            Line::Command(Family::Consult) => return self.consult(i, run, line),
            Line::Prose | Line::Command(Family::Common) => {}
        }
        if self.spells(line) {
            let why = "no sign is pressed where there is a password field: a password is the user's \
                       own to type; `type` writes into any other field";
            return self.done(run, line, What::Bad(why.into()), Flow::Stop(Cut::Parse));
        }
        if let Some(why) = self.config.lacking(line) {
            return self.done(run, line, What::Bad(why), Flow::Stop(Cut::Parse));
        }
        let command = match parse(line, &run.call.space) {
            Ok(command) => command.expect("it is no blank line"),
            Err(error) => {
                return self.done(run, line, What::Bad(error.0), Flow::Stop(Cut::Parse));
            }
        };
        // A number stands for the same control for as long as its window is in front: it is
        // looked up on the newest frame, where the control is now.
        let (command, numbered) = match command {
            Command::Numbered { target, act } => {
                let control = self.world.numbers.meant(target.number, run.numbers);
                let want = Want::numbered(target.number, target.name.as_deref(), control);
                (Command::Act(act.at(want.at)), Some(want))
            }
            command => (command, None),
        };
        if let Command::Act(action) = command {
            // For one that only looks it says that there is nothing to say yet.
            if matches!(action, Action::Wait { .. })
                && !run.acting
                && self.members.ends(i).is_some()
            {
                return self.done(run, line, What::Fine, Flow::Continue);
            }
            // The mouse and the keyboard are the user's until they have answered, or had their time.
            if run.acting && self.policy_leaves_the_hand() {
                return Flow::Blocked;
            }
            if run.thinks.is_some() && run.acting {
                match self.policy_gives_way(i, &action) {
                    Ok(true) => {}
                    Ok(false) => return Flow::Blocked,
                    Err(why) => return self.done(run, line, What::Bad(why.into()), Flow::Continue),
                }
            }
            return self.act(i, run, line, at, action, numbered);
        }
        // A `confirm` is for the action on the next line, and for nothing else. That may come
        // after a wait among the commands prepared.
        if !matches!(command, Command::WaitUntil { .. }) {
            run.confirm = None;
        }
        let acting = run.acting && i == self.actor;
        // A question moves on the task that waits for its answer, not one that goes on beside it.
        let beside = self.rules().goes_on_alone && matches!(command, Command::Ask(_));
        let moves_on = acting
            && !beside
            && matches!(
                command,
                Command::Ask(_)
                    | Command::Handover(_)
                    | Command::Policy(_)
                    | Command::Done(_)
                    | Command::Fail(_)
            );
        let flow = match command {
            Command::Act(_) | Command::Numbered { .. } => unreachable!("handled above"),
            Command::Say(text) => {
                if let Some(task) = self.task.as_mut() {
                    task.said.push(text.clone());
                }
                self.agent_did(i, || Did::Said(text.clone()));
                let said = text.clone();
                let said_now = text.clone();
                let instead = false;
                self.step(
                    run.call.task,
                    Step::Say {
                        text: said.into(),
                        instead,
                    },
                );
                let text = if run.said { format!("\n{text}") } else { text };
                self.send(CoreMessage::Show(Show {
                    state: None,
                    text: Some(ShowText {
                        id: run.call.reply_id.clone(),
                        text: text.into(),
                        append: run.said,
                    }),
                    cost_usd: None,
                }));
                run.said = true;
                run.says.push(said_now);
                self.done(run, line, What::Fine, Flow::Continue)
            }
            Command::Note { to, text } => {
                let what = match self.notes_to(i, &to, text) {
                    Ok(()) => What::Fine,
                    Err(why) => What::Bad(why),
                };
                self.done(run, line, what, Flow::Continue)
            }
            // A note needs no right to act: any agent's is kept, even before the right comes.
            Command::Remember(note) => {
                let task = self.task.as_mut().expect("a reply is read for a task");
                let new = !task.remembered.contains(&note);
                if new {
                    task.remembered.push(note.clone());
                    let over = task.remembered.len().saturating_sub(prompt::NOTES_KEPT);
                    task.remembered.drain(..over);
                }
                run.noted |= new;
                let task_id = task.id;
                self.record(json!({
                    "kind": "task",
                    "event": "remember",
                    "task": task_id,
                    "agent": self.agents[i].config.name,
                    "reply_id": run.call.reply_id,
                    "text": note,
                    "new": new,
                }));
                self.step(task_id, Step::Remember { text: note, new });
                self.done(run, line, What::Fine, Flow::Continue)
            }
            Command::Zoom(_) | Command::Recent if run.call.observation == Observation::A11yTree => {
                let why = "it answers with a picture, and you are shown none";
                self.done(run, line, What::Bad(why.into()), Flow::Continue)
            }
            Command::Find(_)
                if run.call.observation == Observation::Screenshot && !run.lands_as_given() =>
            {
                let why = format!("it {}", request::shown::NO_FIND);
                self.done(run, line, What::Bad(why), Flow::Continue)
            }
            // A look, which needs no right to act. The picture goes with the agent's next
            // request; frames it has seen are not shown again, so that a model that keeps
            // asking ends as one that keeps writing nothing does.
            Command::Recent => {
                let agent = &self.agents[i];
                let what = match self.recent_sheet(&agent.config.name, agent.mind.recent_seen) {
                    Ok(sheet) => {
                        let agent = &mut self.agents[i];
                        agent.mind.recent_seen = Some(sheet.newest);
                        agent.mind.sheet = Some(sheet);
                        run.noted = true;
                        What::Fine
                    }
                    Err(why) => What::Bad(why),
                };
                self.done(run, line, what, Flow::Continue)
            }
            // A team says so once it has done all, and the task ends once that is carried out.
            Command::Done(_) if run.thinks.is_some() && self.still_acts(run) => Flow::Blocked,
            // The end would take the question back, and the action with it.
            Command::Done(_) | Command::Fail(_) if acting && self.is_asking() => {
                let why = "the user is being asked about your action now, and it is done as soon \
                           as they say yes: the task is not over before they have answered";
                self.done(run, line, What::Bad(why.into()), Flow::Stop(Cut::Ended))
            }
            // The model cannot know yet what became of the actions it wrote in this reply: one
            // may be refused, or miss. It says `done` when a screenshot has shown the result.
            Command::Done(_) if acting && run.acts > 0 && run.thinks.is_none() => {
                let why = "you have not seen the result of this reply's actions yet; look at the \
                           next screenshot, then write `done` if it shows the task finished";
                self.done(run, line, What::Bad(why.into()), Flow::Stop(Cut::Ended))
            }
            // Nor what a closer look shows that it asked for in this very reply.
            Command::Done(_) | Command::Fail(_)
                if acting && !run.looks.is_empty() && run.thinks.is_none() =>
            {
                let why = "you asked for a closer look in this same reply and have not seen it yet: \
                           it comes with the next request, so decide then whether the task is over";
                self.done(run, line, What::Bad(why.into()), Flow::Stop(Cut::Ended))
            }
            Command::Done(_) if acting && self.jobs_under_way() => {
                let why = "a job is under way, and the task's end would end it: wait for it, or \
                           stop it first";
                self.done(run, line, What::Bad(why.into()), Flow::Stop(Cut::Ended))
            }
            // Given when the reply has ended ([`Session::answer`]): its later lines belong to it.
            Command::Done(text) => {
                run.answer = Some(Answer { fail: false, text });
                self.done(run, line, What::Fine, Flow::Continue)
            }
            Command::Fail(text) if !acting && self.members.ends(i).is_some() => {
                run.answer = Some(Answer { fail: true, text });
                self.done(run, line, What::Fine, Flow::Continue)
            }
            _ if !acting => {
                let why = "only the agent that holds the right to act may use it";
                self.done(run, line, What::Bad(why.into()), Flow::Continue)
            }
            Command::WaitUntil { ms, until } => self.wait_until(i, run, line, ms, until),
            Command::Find(words) => self.looks_at_more(i, run, line, Wanted::Control(words)),
            Command::Zoom(rect) => self.looks_at_more(i, run, line, Wanted::CloseUp(rect)),
            Command::Confirm(text) => {
                run.confirm = Some(text);
                self.done(run, line, What::Fine, Flow::Continue)
            }
            Command::Ask(_) if self.is_asking() => {
                let why = "the user is being asked about your action now, and one question at a \
                           time stands before them";
                self.done(run, line, What::Bad(why.into()), Flow::Stop(Cut::Ended))
            }
            Command::Ask(text) => {
                self.asks(ToUser {
                    agent: i,
                    task: run.call.task,
                    reply_id: run.call.reply_id.clone(),
                    said: run.said,
                    acts: run.acts,
                    who: run.who(),
                    text,
                });
                self.done(run, line, What::Fine, Flow::Stop(Cut::Ended))
            }
            Command::Policy(text) => match self.policy_asked(i, text, run.acts) {
                Ok(()) => {
                    // What it does begins now: the reply is none that came to nothing.
                    run.noted = true;
                    self.done(run, line, What::Fine, Flow::Stop(Cut::Ended))
                }
                Err(why) => self.done(run, line, What::Bad(why), Flow::Continue),
            },
            Command::Handover(name) => {
                let to = self.agents.iter().position(|agent| {
                    agent.config.name == name && agent.config.may_act && agent.config.live.is_none()
                });
                match to {
                    Some(j) if j != i && !self.members.on() => {
                        self.move_right(j, RightMoved::Handover, Wording::default());
                        self.done(run, line, What::Fine, Flow::Stop(Cut::Ended))
                    }
                    _ if self.members.on() && self.hands_over(i, &name) => {
                        self.done(run, line, What::Fine, Flow::Stop(Cut::Ended))
                    }
                    _ => {
                        let why = format!("no other agent called `{name}` may act");
                        self.done(run, line, What::Bad(why), Flow::Continue)
                    }
                }
            }
            Command::Fail(text) => {
                run.answer = Some(Answer { fail: true, text });
                self.done(run, line, What::Fine, Flow::Continue)
            }
        };
        // One that was not carried out (a hand-over to nobody, a policy where none can be
        // written) moved nothing on: counted, a model that writes it every time would be asked
        // without end.
        run.progress |=
            moves_on && matches!(run.cmds.last(), Some(cmd) if matches!(cmd.what, What::Fine));
        flow
    }

    /// The reply asks to see something more, which needs no right to act.
    fn looks_at_more(&mut self, i: usize, run: &mut Run, line: &str, wanted: Wanted) -> Flow {
        let n = run.looks.iter().filter(|look| wanted.is_like(look)).count() + 1;
        let on = (run.geometry, run.call.space.points);
        let of = screen::zoom::For::Agent(i);
        let looks = match wanted.why_not(run.acts > 0, n) {
            Some(why) => Err(why),
            None => self.look(i, of, (n, line), wanted, on),
        };
        let what = match looks {
            Ok(look) => {
                run.looks.push(look);
                What::Look(look)
            }
            Err(why) => What::Bad(why),
        };
        self.done(run, line, what, Flow::Continue)
    }

    /// Carries out the `done` or `fail` of a reply that has ended, with all of its text.
    pub(in crate::session) fn answer(&mut self, i: usize, run: &Run, answer: Answer) {
        if self.writer_done(i, answer.text.trim()) {
            return;
        }
        let work = self.members.ends(i);
        let acting = run.acting && i == self.actor;
        // A helper's `done` says it has nothing to add, and ends nothing, unless it was given
        // work.
        if work.is_none() && !acting {
            return;
        }
        let mut text = answer.text.trim_end().to_string();
        // What the reply said before its `done` belongs to the answer: a model gives a list a
        // `say` an item as readily as it writes it after `done`. It is the answer's then, and
        // no longer one of the task's remarks.
        if !run.says.is_empty() {
            if let Some(task) = self.task.as_mut() {
                for said in run.says.iter().rev() {
                    if let Some(at) = task.said.iter().rposition(|kept| kept == said) {
                        task.said.remove(at);
                    }
                }
            }
            let mut whole = run.says.join("\n");
            if !text.is_empty() {
                whole.push('\n');
                whole.push_str(&text);
            }
            text = whole;
        }
        let keeps = acting && self.members.keeps_at(i);
        let gives_up = answer.fail && !self.rules().tries_again;
        if let Some(work) = work.filter(|_| !keeps || gives_up) {
            let ok = !answer.fail;
            return self.work_ends(
                work,
                Done {
                    ok,
                    text: text.into(),
                },
            );
        }
        if answer.fail {
            match gives_up {
                true => self.end_task(TaskPhase::Failed, text),
                false => {
                    let note = "`fail` does not end this task.".into();
                    self.not_ended(i, run.who(), note, &text);
                }
            }
        } else if run.thinks.is_some()
            // What a team says is done is done: whoever judges is a part of it.
            || !self.refuses_done(i, Some(run))
                && (self.members.checked(i) || !self.judge_done(i, &run.call.reply_id, &text))
        {
            self.done_stands(i, text.into());
        }
    }

    /// Whether there is here what the commands of `family` are for.
    pub(in crate::session) fn has(&self, family: Family) -> bool {
        match family {
            Family::Common => true,
            Family::List => self.has_list(),
            Family::Jobs => self.has_cli_agents(),
            Family::Memory => self.config.memory.on == Some(true),
            Family::Page => self.reads_pages,
            Family::Watch => self.rules().waits_long,
            Family::Consult => self.config.checks.is_some(),
        }
    }

    /// The same where no line is carried out as it comes. What a model writes there about a list, a
    /// wait or a tool is no prose either, also when this session has none of them.
    pub(in crate::session) fn knows(&self, family: Family) -> bool {
        matches!(family, Family::List | Family::Watch | Family::Consult) || self.has(family)
    }

    /// Notes what became of a line the agent wrote as a command.
    pub(in crate::session) fn done(
        &self,
        run: &mut Run,
        line: &str,
        what: What,
        flow: Flow,
    ) -> Flow {
        run.read.push(line.to_string());
        run.cmds.push(Cmd {
            line: line.to_string(),
            what,
        });
        flow
    }

    /// The replies being written, when work is broken off, with what each had prepared.
    pub(in crate::session) fn replies_break(&mut self, by: Break<'_>) {
        let agents = 0..self.agents.len();
        match by {
            // Cut once the card has the words, for it says so of them.
            Break::Words => {}
            Break::Heard { works } => {
                if works {
                    self.interrupt(self.actor, Cut::Steered);
                }
                self.others_interrupted();
            }
            // One about the task before, by an agent that was woken by its end.
            Break::Begins => {
                for i in agents {
                    if let Some(run) = self.agents[i].mind.run.take() {
                        for call in std::iter::once(&run.call).chain(&run.rival) {
                            self.requests.unsaid(call.id);
                        }
                    }
                }
            }
            Break::Pause => {
                for i in agents {
                    self.stop_run(i, Cut::Lost);
                    self.agents[i].mind.waiting = None;
                }
            }
            Break::Stop { .. } => {
                let cut = self.cut_by_a_stop();
                for i in agents {
                    self.stop_run(i, cut);
                    self.agents[i].mind.next = When::Rest;
                }
            }
            // What an acting agent was writing is not let run on for its cost, as at an end the task
            // came to by itself: its request is cancelled.
            Break::Halt => {
                for i in agents {
                    if self.agents[i].config.may_act {
                        self.stop_run(i, self.cut_by_a_stop());
                    }
                }
            }
            Break::Ends | Break::Ended => {}
            Break::Told => {
                for i in agents {
                    self.stop_run(i, Cut::Ended);
                    self.agents[i].mind.next = When::Rest;
                }
            }
            // Each is in the records as far as it came, also of those that were let run for their
            // cost: that stays unknown.
            Break::Left => {
                let now = Instant::now();
                for i in agents {
                    if let Some(run) = self.agents[i].mind.run.take() {
                        if let Some(rival) = &run.rival {
                            self.requests.unsaid(rival.id);
                        }
                        if !run.ended {
                            self.cut_run(i, &run, Stream::BrokenOff, None, now);
                        }
                    }
                }
                self.none_runs_on();
            }
        }
    }

    /// Stops reading the agent's reply, if one is being read.
    pub(in crate::session) fn stop_run(&mut self, i: usize, cut: Cut) {
        if let Some(mut run) = self.agents[i].mind.run.take() {
            self.drop_review(&run.call.reply_id);
            if run.was_prepared() {
                self.agents[i].mind.waiting = None;
            }
            run.stopped = Some(cut);
            self.finish(i, run);
        }
    }

    /// The reply `run` of agent `i` is read no further.
    fn cut_run(
        &mut self,
        i: usize,
        run: &Run,
        stream: Stream,
        why: Option<CutReason>,
        now: Instant,
    ) {
        match run.thinks {
            Some(_) => self.round_cut(i, run, why, now),
            None => self.cut(&run.call, stream, why, self.read_until(run, now)),
        }
    }

    /// The user said something new, or the team agent `i` works in: what it has under way is
    /// taken back.
    pub(in crate::session) fn interrupt(&mut self, i: usize, cut: Cut) {
        let reply = match self.agents[i].mind.run.take() {
            Some(mut run) => {
                run.stopped = Some(cut);
                let sent = run.acts > 0 || run.revealing.is_some();
                let reply = sent.then(|| run.call.reply_id.clone());
                self.finish(i, run);
                reply
            }
            // Its actions may be of no reply.
            None if self.agents[i].config.thinks() => {
                if let Some(last) = &self.agents[i].mind.last {
                    self.takes_back(&last.cmds);
                }
                None
            }
            None => self.agents[i].mind.last.as_ref().and_then(|last| {
                let open = last.cmds.iter().any(|cmd| match &cmd.what {
                    What::Action(id) => self
                        .world
                        .actions
                        .get(id)
                        .is_some_and(|track| track.fin.is_none()),
                    _ => false,
                });
                open.then(|| last.reply_id.clone())
            }),
        };
        if let Some(reply_id) = reply {
            self.send(CoreMessage::Cancel(Cancel {
                target: CancelTarget::Reply { reply_id },
            }));
        }
    }

    /// The screen changed a lot, and not by our actions: a reply the acting agent is writing was
    /// begun on a screen that is gone. It is read no further, and the agent looks again at once,
    /// unless a reply was cut so since the last action was sent. The actions it sent stay sent;
    /// all of them have settled, or the change would be theirs.
    pub(in crate::session) fn replan(&mut self) {
        // Revalidate a reviewed intention against the new screen as soon as all votes
        // arrive. Do not start another copy of the same operation during that review.
        if self.desk.proposal.is_some() || self.desk.follow.is_some() {
            return;
        }
        let i = self.actor;
        let agent = &self.agents[i];
        // Commands prepared that stand at a wait may wait for just that change.
        let cut = (agent.mind.run.as_ref())
            // What a team gives counts for the screen it says, and the gate checks the place.
            .filter(|run| run.thinks.is_none())
            .is_some_and(|run| !(run.was_prepared() && agent.mind.waiting.is_some()));
        let task = self.task.as_mut().filter(|task| cut && !task.replanned);
        if let Some(task) = task {
            task.replanned = true;
            self.stop_run(i, Cut::Changed);
            self.agents[i].mind.wakes();
        }
    }

    /// A reply is over, read to its end or not.
    pub(in crate::session) fn finish(&mut self, i: usize, mut run: Run) {
        if let Some((_, action::locate::Locate::Later(id))) = run.located.take() {
            self.locate_drop(id);
        }
        if let Some((id, _)) = run.revealing.take().and_then(|on| on.again) {
            self.locate_drop(id);
        }
        let broke_off = run.typing.take();
        let whole = broke_off.is_none();
        if let Some(typing) = broke_off {
            self.breaks_off(i, &mut run, typing);
        }
        // A request that was never made has no usage to come.
        let unmade = self.replaced.forget(run.call.id);
        self.count_round(&run);
        let now = Instant::now();
        self.agents[i].replies += 1;
        let why = match run.stopped {
            Some(Cut::Parse) => CutReason::BadLine,
            Some(Cut::Limit) => CutReason::Limit,
            Some(Cut::NotRun) => CutReason::NotRun,
            Some(Cut::Steered) => CutReason::UserSaid,
            Some(Cut::Lost | Cut::Taken) => CutReason::LostControl,
            Some(Cut::Changed) => CutReason::ScreenChanged,
            Some(Cut::Ended | Cut::Over) | None => CutReason::Ended,
        };
        let taken_back = matches!(
            run.stopped,
            Some(Cut::Steered | Cut::Lost | Cut::Over | Cut::Taken)
        );
        // Cut before either reply began: the hedge is cancelled, and what it cost stays unknown.
        if let Some(rival) = run.rival.take() {
            self.cut(&rival, Stream::BrokenOff, Some(why), json!({}));
        }
        if let Some(check) = run.check.take() {
            self.check_too_late(&run, check);
        }
        if run.thinks.is_some() && taken_back {
            self.takes_back(&run.cmds);
        }
        if !run.ended {
            let stream = match unmade || taken_back {
                // The request is cancelled, and what it cost stays unknown.
                true => Stream::BrokenOff,
                // Otherwise the few tokens still to come are let come: the usage is at the end.
                false => Stream::RunsOn,
            };
            // A reply that ended the task, or asked, is over as far as anyone can tell; the end
            // of its stream follows as for any reply.
            let why = (why != CutReason::Ended || taken_back).then_some(why);
            self.cut_run(i, &run, stream, why, now);
        }
        let (who, prepared) = (run.who(), run.was_prepared());
        if prepared {
            self.has_come(i, &run.cmds);
        }
        if let Some(error) = &run.error {
            self.leave_alone(i, who, error);
        }
        let answered = run.first_text.is_some() && run.error.is_none();
        let any = run
            .cmds
            .iter()
            .any(|cmd| matches!(cmd.what, What::Action(_) | What::Fine | What::Listed(_)));
        let progress = run.progress;
        let sent = (run.cmds.iter()).any(|cmd| matches!(cmd.what, What::Action(_)));
        // What the model wrote in a reply that holds no command, for the user: on one line, cut
        // to a line or two. A plain answer to a question would otherwise reach nobody.
        let words = |of: fn(&What) -> bool| {
            let lines = run.cmds.iter().filter(|cmd| of(&cmd.what));
            let lines: Vec<&str> = lines.map(|cmd| cmd.line.trim()).collect();
            (!any && run.error.is_none())
                .then(|| lines.join(" "))
                .filter(|words| !words.is_empty())
                .map(|words| match words.chars().count() > WORDS_SHOWN {
                    true => words.chars().take(WORDS_SHOWN - 1).chain(['…']).collect(),
                    false => words,
                })
        };
        // The end of the task quotes all of it. While it goes on a command that was not carried out
        // is for the model to mend, and no word to the user.
        let wrote: Option<String> = words(|_| true);
        let said: Option<String> = words(|what| matches!(what, What::Prose));
        let (task_id, reply_id) = (run.call.task, run.call.reply_id.clone());
        // What stands of a text that was being typed, its outcome says.
        if run.used_up && run.cmds.is_empty() && whole {
            self.agents[i].thinks_long = true;
        } else if run.truncated && whole {
            let note = "Your last reply was cut off before its end; its unfinished last line was \
                        not run. Write fewer commands in a reply.";
            self.tell(Whom::Agent(i), note);
        }
        // A reply counts as failed when it was read to its end, or as far as a broken line, and
        // held no command. One that was cut short for another reason is not the model's failure.
        let judged = match run.stopped {
            None | Some(Cut::Parse) => true,
            Some(_) => false,
        };
        let history = self.config.history_replies;
        let thinks = run.thinks.is_some();
        // By now it is known what came of the reply before this one, and soon it is forgotten.
        let line = self.last_in_a_line(i);
        let agent = &mut self.agents[i];
        let last = (agent.mind.last.as_ref()).map(|last| last.reply_id.as_str());
        if let Some(before) = (agent.mind.exchanges.back_mut())
            .filter(|before| last == Some(before.reply_id.as_str()))
        {
            before.line = line;
        }
        if thinks {
            // What came of its lines it is told as facts.
        } else if run.read.is_empty() {
            // Nothing to keep of the reply, so what the request said must be said again.
            agent.mind.mail.not_told(run.user_text);
        } else {
            let user = if run.user_text.is_empty() {
                "(a screenshot)".to_string()
            } else {
                run.user_text
            };
            agent.mind.exchanges.push_back(Exchange {
                reply_id: run.call.reply_id.clone(),
                user,
                assistant: run.read.join("\n"),
                line: None,
            });
            // The newest stays in any case: its line is not there yet.
            let replies = agent.mind.exchanges.len();
            let gone = replies - request::replies::whole(replies, history).max(1);
            for exchange in agent.mind.exchanges.drain(..gone) {
                agent.mind.in_lines.add(exchange.line);
            }
        }
        agent.mind.last = Some(Last {
            reply_id: run.call.reply_id,
            who,
            cmds: run.cmds,
            cut: run.stopped,
            noted: run.noted || run.listed,
            prepared,
            ended: now,
            weighed: false,
            reported: false,
            told: false,
        });
        if thinks && self.writer_leaves(i) {
            return;
        }
        let running = self
            .task
            .as_ref()
            .is_some_and(|task| task.state == TaskState::Running);
        // It looks again once its close-ups have come, or what it looked for, on the same
        // screen: they are what it waits for, not a change of the screen.
        let looks = !run.looks.is_empty();
        if looks {
            self.agents[i].mind.wakes();
        }
        if thinks && run.error.is_none() && self.decides(i) {
            self.forget_old_actions();
            self.agents[i].mind.retry.answered(who);
            return self.thought(i, run.frame_received, run.noted || looks);
        }
        if self.members.on() && !self.acts_now(i) {
            if judged {
                // What needs the right to act is no failure of one that does not have it.
                let any = any || run.stopped.is_none() && !run.read.is_empty();
                self.look_over(i, run.error.as_ref(), any);
            }
            return;
        }
        if i != self.actor || !running {
            return;
        }
        let persistent = self.rules().tries_again;
        let mind = &mut self.agents[i].mind;
        if answered {
            mind.retry.answered(who);
            self.reached();
        }
        let mind = &mut self.agents[i].mind;
        // A reply that was cut short is not the model's failure, but for one of a persistent task
        // whose target was not there.
        if !judged && !(persistent && run.stopped == Some(Cut::NotRun)) {
            return;
        }
        // What comes of its actions is not known yet ([`Session::weigh`]). A new note moves on what
        // the agent knows, not the screen: there is no change to wait for, and reading a long table
        // takes a few such replies. Talk alone does not move a task on, nor do notes that repeat
        // others: a model that only ever says things would be asked for as long as the budget
        // lasts.
        if progress && !(persistent && sent) || run.noted || run.listed && !persistent {
            mind.moved();
            if !progress {
                mind.wakes();
            }
        }
        self.forget_old_actions();
        if progress || run.noted || looks || run.listed && !persistent {
            return;
        }
        // In a team that is for the one that has the task itself: whoever gave out a part of it
        // hears that it came to nothing.
        if persistent && self.members.keeps_at(i) {
            match &run.error {
                Some(error) => self.again(i, request::backup::trouble(error), who, &error.words()),
                None => self.again(i, Trouble::Nothing, who, &Wording::default()),
            };
            // The same words again are no news.
            let last = self.task.as_ref().and_then(|task| task.said.last());
            if let Some(words) = said.filter(|words| last != Some(words)) {
                self.show_words(task_id, reply_id, words);
            }
            return;
        }
        let ran = self.task_ran();
        let again = match &run.error {
            Some(error) => match self.turns_to_backup(i, who, error) {
                Some(again) => again,
                None => return,
            },
            None => (self.agents[i].mind.retry).after(Trouble::Nothing, who, ran),
        };
        let most = self.config.retry.in_a_row;
        let failed = self.agents[i].mind.retry.in_a_row();
        // Nobody can be asked for long: more tries would only fail.
        let long = !self.nobody_for(i).is_zero();
        if let Some(error) = &run.error {
            // A request that failed is asked again a little later, not at once.
            self.agents[i].mind.next = When::Later {
                at: now + again.wait,
                changed: None,
            };
            self.after(again.wait, Timer::Tick);
            if self.waits_for_the_way(i, error, again.wait) {
                return;
            }
            // Said each time: with a limit of 20 s for the first piece, three failures take a
            // minute, which the user would otherwise wait through with nothing on the screen.
            if failed < most && !long {
                let text = say!("notice.tries_again", why = error.words());
                self.notice(text);
            }
        }
        if failed >= most || long {
            let (text, stuck) = match &run.error {
                Some(error) => {
                    let why = error.words();
                    match long {
                        true => (
                            say!("end.model_away", why = &why),
                            say!("stuck.model_away", why = why),
                        ),
                        false => (
                            say!("end.model_silent", times = most, why = &why),
                            say!("stuck.model_silent", times = most, why = why),
                        ),
                    }
                }
                None if any => (
                    say!("end.no_action", times = most),
                    say!("stuck.no_action", times = most),
                ),
                None => (
                    match &wrote {
                        Some(words) => say!("end.no_command_but", times = most, words = words),
                        None => say!("end.no_commands", times = most),
                    },
                    say!("stuck.no_command", times = most),
                ),
            };
            if let Some(work) = self.members.ends(i) {
                let relieved = self.members.relieved(i);
                self.stalls(i, RightMoved::NoChange, &stuck, true);
                if long && relieved {
                    self.notice(say!("text.sentence", what = &text));
                }
                self.work_ends(work, Done::no(text));
                if !relieved {
                    return;
                }
            } else {
                if let Some(error) = &run.error {
                    self.shows_trouble(&run.call.model, error, false);
                }
                return self.end_task(TaskPhase::Failed, text);
            }
        }
        if let Some(words) = said {
            self.show_words(task_id, reply_id, words);
        }
    }
}

/// The lines to run for one of a reply, which arrived at `at`, as [`Run::backlog`] has them.
pub(in crate::session) fn to_run(
    line: String,
    at: Instant,
) -> Vec<(String, Instant, Option<String>)> {
    let mut lines: Vec<_> = lines_of(&line)
        .into_iter()
        .map(|line| (line, at, None))
        .collect();
    if lines.len() > 1 {
        lines[0].2 = Some(line);
    }
    lines
}

/// Takes a piece of a model's reply into it.
pub(in crate::session) fn feed(run: &mut Run, item: Option<Result<Event, ra_model::Error>>) -> Fed {
    match item {
        Some(Ok(Event::Sent { at })) => run.call.sent = Some(at),
        Some(Ok(Event::FirstByte { at })) => run.first_byte = Some(at),
        Some(Ok(Event::Text { delta, at })) => {
            run.first_text.get_or_insert(at);
            let room = REPLY_TEXT_KEPT.saturating_sub(run.text.chars().count());
            run.text.extend(delta.chars().take(room));
            run.text_cut |= delta.chars().count() > room;
            if let Some(lines) = run.lines.as_mut() {
                let lines = lines.push(&delta).into_iter();
                run.backlog.extend(lines.flat_map(|line| to_run(line, at)));
            }
        }
        Some(Ok(Event::End { at, stop, usage })) => {
            // A reply may end without a line end. One the provider cut short ends in the middle
            // of a line: `type hello wor` is not what the model meant to type.
            match (run.lines.take().and_then(Lines::finish), stop) {
                (Some(line), ra_model::Stop::Complete) => run.backlog.extend(to_run(line, at)),
                (Some(_), _) => run.truncated = true,
                (None, _) => {}
            }
            run.used_up = stop == ra_model::Stop::Length;
            run.ended = true;
            return Fed::Ended(Ok((at, stop, usage)));
        }
        Some(Err(error)) => {
            run.lines = None;
            run.ended = true;
            run.error = Some(error.clone());
            return Fed::Ended(Err(error));
        }
        None => {
            run.lines = None;
            run.ended = true;
            run.error = Some(unended());
            return Fed::Ended(Err(unended()));
        }
    }
    Fed::More
}
