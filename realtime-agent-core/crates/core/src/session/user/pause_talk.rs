//! What the user says to a paused task (`pause.rs`). It goes on only once they have said that it
//! does, and a question is no such word: what they say goes to the model of the agent that acts, in
//! a request of its own, whose reply is either an answer for the user or the one word that they want
//! the task to go on. What it has for the user's memory is done as in any reply (`memory.rs`), and
//! nothing else in it does anything. When the Live agent acts, which answers no request, the first
//! turn-based one is asked.

use std::time::Duration;

use ra_commands::{Family, Line, Where, split_description, what_is};
use ra_model::{Event, Observation, Part, Request, Role, Stop, Turn};
use ra_protocol::{CoreMessage, Show, ShowText};
use ra_words::{Wording, say};
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::config::AgentConfig;
use crate::instant::goes_on;
use crate::progress::{CutReason, RequestKind, Step};
use crate::prompt::{self, Sticky};
use crate::session::members::replaced::most_usd;
use crate::session::request::requests::{Making, Owner, Reading, Stream};
use crate::session::task::breaks::Break;
use crate::session::task::memory::Remembered;
use crate::session::task::pause::in_words;
use crate::session::{Call, End, Session, Task, TaskState, Timer, Which, unended};

/// How many of the agent's last replies go with the user's words.
const REPLIES: usize = 3;
/// How long after a piece of the user's words no more of the utterance is to come. A provider may send an
/// utterance whole or in pieces.
const WORDS_WHOLE: Duration = Duration::from_millis(500);
/// How long the user's words may come after the job Live made of them: words came 0.85 s after
/// their end and a tool call 1.1 s after it (`live/mod.rs`), and nothing says that they keep that
/// order.
const WORDS_LATE: Duration = Duration::from_millis(1500);

/// For Live, while the task stands at a limit.
pub(crate) const ONLY_THE_USER: &str = "Only the user lets it go on, for more than it was allowed: \
    with Continue on the card, or by saying \"continue\" and nothing else. Nothing that you hand \
    over does.";

/// For the models, in the place of an answer that had no words.
const REMEMBERED: &str = "(the user's memory is changed as they asked)";

/// What was said since the task was paused.
#[derive(Default)]
pub(in crate::session) struct Talk {
    /// What is answered, a line for each side's words, oldest first.
    before: Vec<String>,
    /// What is not: a request is out for it, or was in vain.
    open: Vec<Said>,
    /// Live handed over a job before the user's words were written down: asked about once they
    /// are, or then.
    words_by: Option<Instant>,
    /// The last piece of what the user said to Live.
    heard: Option<Instant>,
    /// Its model has said that the task goes on: it does then, unless more is said.
    goes_on_at: Option<Instant>,
    asked: Option<Asked>,
}

struct Said {
    text: String,
    /// The Live call that handed it over: then these are the Live agent's words, not the user's.
    call: Option<String>,
    /// It is for the task, and lets no pause go on: the user began to say it before this one,
    /// which they did not know of, a client outside said it, or no model may be asked what it
    /// means.
    before: bool,
}

/// The request for the open words, until its reply has ended.
struct Asked {
    call: Call,
    /// What it was told.
    text: String,
    first_byte: Option<Instant>,
    reply: String,
}

/// What a reply says, but for its lines for the user's memory.
enum Meant {
    GoOn,
    /// Words for the user.
    Answer(String),
    /// Neither.
    Nothing,
    /// Both, or a command beside the word that it goes on.
    Unclear,
}

impl Meant {
    /// What `reply` says, and its lines for the user's memory; `has`: [`Session::knows`].
    /// [`prompt::GO_ON`] lets the task go on when it stands alone: beside anything else it
    /// is not clear what the model took the words for. The other commands are left out of an answer:
    /// only a task that runs can have them done.
    fn of(reply: &str, has: impl Fn(Family) -> bool) -> (Self, Vec<&str>) {
        let (mut go_on, mut command) = (false, false);
        let (mut words, mut memory) = (Vec::new(), Vec::new());
        for line in reply.lines().map(str::trim) {
            match what_is(line, Where::Paused, &has) {
                Line::Nothing => {}
                Line::Prose if is_go_on(line) => go_on = true,
                Line::Prose => words.push(line),
                // `say` alone of these goes here.
                Line::Command(Family::Common) => {
                    let (_, said) = split_description(line);
                    match said.split_once(char::is_whitespace) {
                        Some((_, said)) => words.push(said.trim()),
                        None => command = true,
                    }
                }
                Line::Command(Family::Memory) => memory.push(line),
                Line::Command(
                    Family::List | Family::Jobs | Family::Page | Family::Watch | Family::Consult,
                ) => unreachable!("none of them goes here"),
                Line::NotHere(..) => command = true,
            }
        }
        let meant = match (go_on, words.is_empty()) {
            (true, true) if !command => Self::GoOn,
            (true, _) => Self::Unclear,
            (false, false) => Self::Answer(words.join("\n")),
            (false, true) => Self::Nothing,
        };
        (meant, memory)
    }
}

/// Whether the model says that the task goes on, with whatever marks around it.
fn is_go_on(line: &str) -> bool {
    line.trim_matches(['`', '*', '"', '.'])
        .replace(' ', "_")
        .eq_ignore_ascii_case(prompt::GO_ON)
}

impl Session {
    /// The user said `text` to the paused task, or the Live agent handed it over for them in its
    /// call `call`.
    pub(in crate::session) fn said_to_paused(&mut self, text: String, call: Option<String>) {
        let handed = call.is_some();
        if !handed {
            self.user_said(&text);
        }
        self.waits_anew();
        if self.at_limit_hears(&text, call.as_deref()) {
            return;
        }
        self.talk.open.push(Said {
            text,
            call,
            before: false,
        });
        if handed && self.live_unwritten() {
            self.talk_cancel(CutReason::UserSaid);
            self.talk.words_by = Some(Instant::now() + WORDS_LATE);
            return self.after(WORDS_LATE, Timer::Tick);
        }
        self.ask_the_talk();
    }

    /// At a limit only the user's own yes lets the task go on: what the Live agent says that they
    /// want does not. At the limit of what it may spend no model is asked what their words mean
    /// either. Returns whether nothing more is to be done about `text`.
    fn at_limit_hears(&mut self, text: &str, call: Option<&str>) -> bool {
        let at = self.task.as_ref().and_then(Task::at_limit);
        // Nor is there anybody to ask when a team without a model has the task alone.
        let unread = call.is_none() && self.only_teams_think();
        if at.is_none() && !unread {
            return false;
        }
        if let Some(call) = call {
            let answer = match self.talk.goes_on_at {
                Some(_) => "The user said so themselves: the task goes on.".to_string(),
                None => format!("Nothing done. {ONLY_THE_USER}"),
            };
            self.live_resolve(call, answer);
        } else if goes_on(text, &self.config.instant) {
            self.talk_continued();
            self.resume();
        } else if unread || at.is_some_and(|at| at.which == Which::Usd) {
            self.talk.open.push(Said {
                text: text.to_string(),
                call: None,
                before: true,
            });
            self.next_run += 1;
            let why = match unread {
                true => say!("paused.no_model"),
                false => say!("paused.spent"),
            };
            let text = why.then(say!("paused.hears_later"));
            self.tell_paused(format!("paused-{}", self.next_run), text);
        } else {
            return false;
        }
        true
    }

    /// Whether an agent without a model works, and none is there with one that could read words.
    fn only_teams_think(&self) -> bool {
        let agents = || self.agents.iter().map(|agent| &agent.config);
        agents().any(AgentConfig::thinks)
            && agents().all(|agent| agent.thinks() || agent.live.is_some())
    }

    /// The user had begun to say `text` when the task was paused, or paused anew: it stays paused,
    /// and hears them once it goes on.
    pub(in crate::session) fn said_before_the_pause(&mut self, text: String) {
        self.keep_for_later(text);
        self.next_run += 1;
        let text = say!("paused.said_before");
        self.tell_paused(format!("paused-{}", self.next_run), text);
    }

    /// The paused task hears `text` once it goes on, and that lets it not go on.
    pub(super) fn keep_for_later(&mut self, text: String) {
        self.user_said(&text);
        self.talk.open.push(Said {
            text,
            call: None,
            before: true,
        });
    }

    /// The task's step and record of the user's words.
    fn user_said(&mut self, text: &str) {
        let id = self.task.as_ref().expect("the caller has one").id;
        self.record(json!({"kind": "task", "event": "user", "text": text}));
        self.step(id, Step::User { text: text.into() });
    }

    /// The user said something to Live while the task is paused. A job made of their words is
    /// read with these.
    pub(in crate::session) fn talk_heard(&mut self) {
        self.waits_anew();
        if self.task.as_ref().and_then(Task::at_limit).is_some() {
            let said = self.live_said_last().unwrap_or_default();
            let whole = Instant::now() + WORDS_WHOLE;
            self.talk.goes_on_at = goes_on(&said, &self.config.instant).then_some(whole);
            return self.after(WORDS_WHOLE, Timer::Tick);
        }
        self.talk.heard = Some(Instant::now());
        if self.talk.open.iter().any(|said| said.call.is_some()) {
            self.ask_the_talk();
        }
    }

    /// The words Live's job was made of have not come in time.
    pub(in crate::session) fn mind_the_talk(&mut self, now: Instant) {
        if self.talk.words_by.is_some_and(|by| now >= by) {
            self.answer_unheard();
            self.ask_the_talk();
        }
        if self.talk.goes_on_at.is_some_and(|at| now >= at) {
            self.talk_goes_on();
        }
    }

    /// Asks what the open words want, in place of a request still out.
    fn ask_the_talk(&mut self) {
        self.talk_cancel(CutReason::UserSaid);
        self.talk.words_by = None;
        // What Live says they want counts only beside what they were heard to say.
        if self.live_heard_paused().is_none() {
            self.answer_unheard();
        }
        if self.talk.open.iter().all(|said| said.before) || self.over_budget() {
            return;
        }
        let turn_based = |i: &usize| {
            let agent = &self.agents[*i].config;
            agent.live.is_none() && !agent.thinks()
        };
        let i = Some(self.actor)
            .filter(turn_based)
            .or_else(|| (0..self.agents.len()).find(turn_based));
        let Some(i) = i else {
            return self.nobody_reads_them();
        };
        let agent = &self.agents[i];
        let backup = (agent.backup.as_ref()).filter(|_| self.asks_backup(i));
        let (model, observation) = match backup {
            Some(backup) => (backup.model.clone(), backup.observation),
            None => (
                agent.model.clone(),
                agent.config.observation.unwrap_or_default(),
            ),
        };
        // A picture from before the capture stopped is not the screen now.
        let seen = observation != Observation::A11yTree
            && self.capture_down.is_none()
            && !self.screen_hidden()
            && self.world.frame.is_some();
        let text = self.talk_text(i, seen);
        let mut parts = vec![Part::Text(text.clone())];
        if seen {
            parts.push(Part::Jpeg(self.shown(Observation::default())));
        }
        let request = Request {
            system: prompt::PAUSED.to_string() + &self.memory_told_paused(),
            turns: vec![Turn {
                role: Role::User,
                parts,
            }],
            max_output_tokens: agent.reply_tokens(),
            effort: None,
        };
        let most = model.prices().map(|prices| most_usd(prices, &request));
        if !self.is_left(most) {
            self.next_run += 1;
            let reply_id = format!("paused-{}", self.next_run);
            return self.unanswered_paused(reply_id, say!("paused.over_budget"));
        }
        let call = self.out(Making {
            owner: Owner::Talk,
            agent: i,
            model: model.name().to_string(),
            most,
            basis: self.newest_frame().filter(|_| seen),
            step: Some((RequestKind::Answer, None)),
            reply: Reading::Here(model.stream(request)),
        });
        self.talk.asked = Some(Asked {
            call,
            text,
            first_byte: None,
            reply: String::new(),
        });
    }

    /// The Live agent is the only one, and answers no request. What the user told it aloud it has
    /// read itself; what they typed is read by nobody.
    fn nobody_reads_them(&mut self) {
        if self.talk.open.iter().any(|said| said.call.is_some()) {
            return self.talk_goes_on();
        }
        self.next_run += 1;
        let reply_id = format!("paused-{}", self.next_run);
        self.unanswered_paused(reply_id, say!("paused.no_model"));
    }

    /// What the model is told: the task as it stands, why it is paused, and what was said.
    fn talk_text(&self, i: usize, screenshot: bool) -> String {
        let task = self.task.as_ref().expect("a task is paused");
        let TaskState::Paused { by, .. } = task.state else {
            unreachable!("the caller saw it paused");
        };
        let agent = &self.agents[i];
        let skip = agent.mind.exchanges.len().saturating_sub(REPLIES);
        let mut older = agent.mind.in_lines.clone();
        for exchange in agent.mind.exchanges.iter().take(skip) {
            older.add(exchange.line.clone());
        }
        let mut work = older.told();
        for exchange in agent.mind.exchanges.iter().skip(skip) {
            work.push_str(&format!(
                "{}\nYou replied:\n{}\n",
                exchange.user.trim_end(),
                exchange.assistant
            ));
        }
        if let Some(last) = agent.mind.last.as_ref().filter(|last| !last.reported) {
            let (results, cut, _) = self.results(last);
            work.push_str(&prompt::sticky(&Sticky {
                results: &results,
                cut: cut.as_deref(),
                prose: 0,
                notes: &[],
                inbox: &[],
                user: &[],
            }));
        }
        let since = task.waiting_since.expect("a paused task waits");
        let of = |handed: bool| -> Vec<&str> {
            (self.talk.open.iter())
                .filter(|said| said.call.is_some() == handed && !said.before)
                .map(|said| said.text.as_str())
                .collect()
        };
        let mut before = self.talk.before.clone();
        for said in self.talk.open.iter().filter(|said| said.before) {
            before.push(format!("The user, before this pause: {}", said.text));
        }
        prompt::paused(&prompt::Paused {
            task: &task.text,
            user: &task.user,
            notes: &task.remembered,
            list: &self.list_text(false, false, true),
            work: &work,
            since: &in_words((Instant::now() - since).as_secs()),
            why: &self.stopped_in_words(by),
            before: &before,
            now: &of(false),
            handed: &of(true),
            heard: &self.live_heard_paused().unwrap_or_default(),
            screenshot,
        })
    }

    /// A piece of the reply to the user's words.
    pub(in crate::session) fn on_talk(&mut self, item: Option<Result<Event, ra_model::Error>>) {
        let asked = self.talk.asked.as_mut().expect("it is out");
        let end = match item {
            Some(Ok(Event::Sent { at })) => {
                asked.call.sent = Some(at);
                return;
            }
            Some(Ok(Event::FirstByte { at })) => {
                asked.first_byte = Some(at);
                return;
            }
            Some(Ok(Event::Text { delta, .. })) => {
                let first = asked.reply.is_empty();
                asked.reply.push_str(&delta);
                if first {
                    let (task, reply_id) = (asked.call.task, asked.call.reply_id.clone());
                    self.step(task, Step::FirstText { reply_id });
                }
                return;
            }
            Some(Ok(Event::End { at, stop, usage })) => Ok((at, stop, usage)),
            Some(Err(error)) => Err(error),
            None => Err(unended()),
        };
        let asked = self.talk.asked.take().expect("seen above");
        self.talk_replied(asked, end);
    }

    fn talk_replied(&mut self, asked: Asked, end: Result<End, ra_model::Error>) {
        let (meant, came) = match &end {
            Ok((_, stop, _)) => self.talk_read(&asked, *stop == Stop::Complete),
            Err(_) => (Meant::Nothing, Remembered::Nothing),
        };
        let mut more = self.talk_says(&asked);
        more["first_byte_core_ms"] = json!(asked.first_byte.map(|at| self.ms(at)));
        more["outcome"] = json!(match (&meant, &came) {
            (Meant::GoOn, _) => "goes on",
            (Meant::Answer(_), _) => "answered",
            (Meant::Nothing, Remembered::Shown | Remembered::Later) => "remembered",
            _ => "neither",
        });
        let error = end.as_ref().err().map(ra_model::Error::words);
        let reply_id = asked.call.reply_id.clone();
        self.over(&asked.call, end, more, |session, _| {
            session.talk_means(reply_id, meant, came, error);
        });
    }

    /// What the reply `reply_id` means is done; `error`: why there is none.
    fn talk_means(
        &mut self,
        reply_id: String,
        meant: Meant,
        came: Remembered,
        error: Option<Wording>,
    ) {
        match (meant, came.in_words()) {
            (Meant::Answer(words), beside) => {
                let words = match beside {
                    None => words.into(),
                    Some(beside) => say!("text.lines", first = words, next = beside),
                };
                self.answered_paused(reply_id, Some(words));
            }
            // The budget ends the task, right after this.
            _ if self.over_budget() => {}
            // What was not kept it may see to itself: it has the user's words again.
            (Meant::GoOn, _) => {
                let now = Instant::now();
                let handed = self.talk.open.iter().any(|said| said.call.is_some());
                let whole = self
                    .talk
                    .heard
                    .filter(|_| handed)
                    .map(|at| at + WORDS_WHOLE);
                match whole.filter(|at| now < *at) {
                    Some(at) => {
                        self.talk.goes_on_at = Some(at);
                        self.after(at - now, Timer::Tick);
                    }
                    None => self.talk_goes_on(),
                }
            }
            (Meant::Nothing, words) if matches!(came, Remembered::Shown | Remembered::Later) => {
                self.answered_paused(reply_id, words);
            }
            (Meant::Nothing, Some(why)) => self.unanswered_paused(reply_id, why),
            (Meant::Nothing | Meant::Unclear, _) => {
                let why = match error {
                    Some(why) => {
                        say!("text.sentence", what = say!("end.model_away", why = why))
                    }
                    None => say!("paused.unclear"),
                };
                self.unanswered_paused(reply_id, why);
            }
        }
    }

    /// Reads the reply, which is `whole` or was cut off, and does what it has for the user's memory.
    fn talk_read(&mut self, asked: &Asked, whole: bool) -> (Meant, Remembered) {
        let (mut meant, mut memory) = Meant::of(&asked.reply, |family| self.knows(family));
        // What was cut off might have gone on.
        if !whole {
            memory.pop_if(|line| asked.reply.trim_end().ends_with(*line));
            if matches!(meant, Meant::GoOn) {
                meant = Meant::Unclear;
            }
        }
        (meant, self.memory_while_paused(asked.call.task, &memory))
    }

    /// What its record says beside what every record of a request does. The question quotes the
    /// agent's replies.
    fn talk_says(&self, asked: &Asked) -> Value {
        json!({
            "paused": true,
            "question": ra_commands::memory::without(&asked.text),
            "text": ra_commands::memory::without(&asked.reply),
        })
    }

    /// The user wants the task to go on.
    fn talk_goes_on(&mut self) {
        self.talk_cancel(CutReason::UserSaid);
        let calls: Vec<String> =
            (self.talk.open.iter().filter_map(|said| said.call.clone())).collect();
        let answer = match self.live_has_work() {
            true => "Your work goes on.",
            false => "Passed on to the working agent: its job goes on.",
        };
        for call in calls {
            self.live_resolve(&call, answer.into());
        }
        self.resume();
    }

    /// The model answered the user: they are shown it, and have the whole time again to say what
    /// becomes of the task. Without `words` it did what they wanted of their memory, which the card
    /// shows.
    fn answered_paused(&mut self, reply_id: String, words: Option<Wording>) {
        let task = self.task.as_mut().expect("a task is paused");
        task.said.extend(words.as_deref().map(str::to_string));
        let answer = words.as_deref().unwrap_or(REMEMBERED);
        let heard: Vec<Said> = (self.talk.open)
            .extract_if(.., |said| !said.before)
            .collect();
        for said in heard {
            let who = match &said.call {
                None => "The user",
                Some(_) => "The voice assistant, for the user",
            };
            self.talk.before.push(format!("{who}: {}", said.text));
            if let Some(call) = said.call {
                self.live_resolve(
                    &call,
                    format!(
                        "The job is still paused: the user has not said that it goes on. The \
                         working agent answers: {answer}"
                    ),
                );
            }
        }
        self.talk.before.push(format!("You: {answer}"));
        match words {
            Some(words) => self.tell_paused(reply_id, words),
            None => self.waits_anew(),
        }
    }

    /// Nothing came of the user's words, which stay for the next request or for the task.
    fn unanswered_paused(&mut self, reply_id: String, why: Wording) {
        self.answer_handed(
            "The job is still paused: the working agent could not read what the user wants. Ask \
             them to press Continue.",
        );
        self.tell_paused(reply_id, why.then(say!("paused.still")));
    }

    fn tell_paused(&mut self, reply_id: String, text: Wording) {
        let id = self.task.as_ref().expect("a task is paused").id;
        let say = Step::Say {
            text: text.clone(),
            instead: false,
        };
        self.step(id, say);
        self.send(CoreMessage::Show(Show {
            state: None,
            text: Some(ShowText {
                id: reply_id,
                text,
                append: false,
            }),
            cost_usd: None,
        }));
        self.waits_anew();
    }

    /// What Live handed over stands for words that never came as text.
    fn answer_unheard(&mut self) {
        self.answer_handed(
            "The job is still paused: what the user said did not come as text, so nothing shows \
             that they want it to go on. Ask them to press Continue.",
        );
    }

    /// Takes the words Live handed over out of the open ones, and answers their calls.
    fn answer_handed(&mut self, answer: &str) {
        let handed = self.talk.open.extract_if(.., |said| said.call.is_some());
        let calls: Vec<String> = handed.filter_map(|said| said.call).collect();
        for call in calls {
            self.live_resolve(&call, answer.into());
        }
    }

    /// The user speaks to Live again: what it made of their words before counts for nothing.
    pub(in crate::session) fn talk_spoken_over(&mut self) {
        let all = self.talk.open.len();
        self.answer_handed(
            "Not passed on: the user speaks on, and the job is still paused. Hand over what they \
             want once they have said it.",
        );
        if self.talk.open.len() < all {
            self.ask_the_talk();
        }
    }

    /// Live's call `call` is taken back, and its words with it.
    pub(in crate::session) fn talk_withdraw(&mut self, call: &str) {
        let all = self.talk.open.len();
        (self.talk.open).retain(|said| said.call.as_deref() != Some(call));
        if self.talk.open.len() < all {
            self.ask_the_talk();
        }
    }

    /// The request still out is cancelled: what it would say is asked for no more.
    fn talk_cancel(&mut self, why: CutReason) {
        self.talk.goes_on_at = None;
        let Some(asked) = self.talk.asked.take() else {
            return;
        };
        let more = self.talk_says(&asked);
        self.cut(&asked.call, Stream::BrokenOff, Some(why), more);
    }

    /// The user pressed Continue. What they typed goes with the task; what only Live said that
    /// they said does not.
    pub(in crate::session) fn talk_continued(&mut self) {
        self.talk_cancel(CutReason::UserSaid);
        self.answer_handed(
            "The user pressed Continue, and the job goes on. This was not passed on: call \
             `delegate` again if it still matters.",
        );
    }

    /// What was said to the paused task, when work is broken off.
    pub(in crate::session) fn talk_break(&mut self, by: Break<'_>) {
        match by {
            Break::Told => {
                self.talk_cancel(CutReason::Ended);
                self.answer_handed("The job has ended: nothing was passed on.");
                self.talk = Talk::default();
            }
            Break::Left => self.talk_cancel(CutReason::Ended),
            // It is for the task that goes on (`take_up_the_talk`).
            Break::Words | Break::Heard { .. } => {}
            // Nothing is said to a task that is not paused.
            Break::Begins | Break::Pause => {}
            // Where the paused task ends with it, that is its end.
            Break::Stop { .. } | Break::Halt | Break::Ends | Break::Ended => {}
        }
    }

    /// What was said and answered while the task was paused, for the agent that goes on with it,
    /// and what the user and Live said to each other, with what Live made of it as Live's.
    pub(in crate::session) fn said_meanwhile(&self) -> String {
        let mut text = String::new();
        if !self.talk.before.is_empty() {
            let before = self.talk.before.join("\n  ");
            text = format!("\nWhat was said meanwhile:\n  {before}");
        }
        if let Some(heard) = self.live_heard_paused() {
            text.push_str(&format!(
                "\nWhat the user and the voice assistant said to each other meanwhile, as it was \
                 heard:\n{heard}"
            ));
        }
        for said in self.talk.open.iter().filter(|said| said.call.is_some()) {
            text.push_str(&format!(
                "\nThe assistant handed this over for the user, in its own words, and may have \
                 taken them wrong: {}",
                said.text
            ));
        }
        text
    }

    /// The task goes on, with the words nobody answered: the user's own, and not what Live made
    /// of them.
    pub(in crate::session) fn take_up_the_talk(&mut self) {
        let talk = std::mem::take(&mut self.talk);
        if talk.open.is_empty() {
            return;
        }
        self.break_off(Break::Words);
        self.began_heard();
        let (handed, typed): (Vec<Said>, Vec<Said>) =
            (talk.open.into_iter()).partition(|said| said.call.is_some());
        let mut words: Vec<String> = typed.into_iter().map(|said| said.text).collect();
        if !handed.is_empty()
            && let Some(heard) = self.live_said_last()
        {
            self.user_said(&heard);
            words.push(heard);
        }
        for text in &words {
            self.works_said(text);
            self.task_hears(text);
        }
    }
}
