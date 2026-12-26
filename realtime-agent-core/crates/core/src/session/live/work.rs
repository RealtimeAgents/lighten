//! Live at work. A team may give the Live agent work as it does any member ([`crate::member`]);
//! what is different is that its loop is a session that stays open: nobody asks it round after
//! round, it is told, and goes on by itself until it says how the work stands.
//!
//! - It is given work: the session that is open is told of it, and where none is, one is opened
//!   for the work alone, which hears no microphone, says nothing to anybody and closes with the
//!   task. Its actions are the task's then, and it holds the right to act for as long as the work
//!   does.
//! - What it is told goes in with the result of its next call, or at once when it is at rest; what
//!   it cannot go on without (the user's typed words, the right to act that is its own again) at once.
//! - The work is over when it says so with its tool `work`. A turn that ends without that and
//!   without a call is no end: it is told to go on, and after as many in a row as end the work of
//!   any member its work has failed. One that only looks on ([`crate::member::Cx::beside`]) has
//!   nothing to end: it is told something when it is to look, and at no other time.
//! - It gives work itself with its tool `delegate`, to the member behind it that the team names
//!   ([`LiveParts::behind`]), which has the right to act meanwhile if Live had it; what came of that it is
//!   told.
//! - What it had ready is void as any member's is (`written.rs`, `act.rs`). What it decided before
//!   that and has not come yet is kept out here: its session is opened anew
//!   ([`LiveParts::stays_open`]), or the call is known by its reply and its time ([`Before`]).
//!
//! What the user says aloud it hears itself, at work or not, and it is no work: it stays in the
//! conversation, and goes to the others only with what Live gives them to do. Aloud too the user
//! answers what it asked them, and lets work that is paused go on.
//!
//! [`LiveParts::stays_open`]: crate::hand::LiveParts::stays_open
//! [`LiveParts::behind`]: crate::hand::LiveParts::behind

use std::sync::Arc;
use std::time::Duration;

use ra_commands::{Family, Line, Where, goals, what_is};
use ra_model::{LiveIn, LiveOut, LiveSetup, LiveTool};
use ra_protocol::{Cancel, CancelTarget, CoreMessage, LivePhase, LiveStart};
use ra_words::Wording;
use serde::Deserialize;
use serde_json::json;
use tokio::time::Instant;

use super::{CallState, On, Pending, UNSEEN, talk_for_the_job};
use crate::config::LiveConfig;
use crate::member::{By, Did, Done, Goal, Told, With, Words};
use crate::progress::Step;
use crate::retry::{Trouble, Who};
use crate::session::request::tell::Whom;
use crate::session::task::of_task::When;
use crate::session::user::pause_talk::ONLY_THE_USER;
use crate::session::{Cmd, Last, Session, TaskState, Timer, What};

/// The name of the tool that says how the work stands.
pub(super) const TOOL: &str = "work";
/// How what the model is told of its work begins.
pub(super) const HEAD: &str = "[From the app, about your work. Nobody said this aloud.]";
/// How what it is to say of its work begins.
pub(super) const SAY: &str = "[From the app, about your work. Say this to the user now, once, in \
                              the language they speak.]";
/// What a call is told while the work is paused and the user is there to say that it goes on.
const PAUSED: &str = "Nothing ran: your work is paused, and goes on when the user says so. Call \
                      `work` with state `go_on` once they have.";
/// What it is told of the list of a persistent task, which is over when nothing is left on it.
const LIST: &str = "This task goes on until nothing is left on its list, and you keep that: write \
                    it first, and mark on it what the newest picture shows. Its lines are commands \
                    of `act`, before its actions or alone in a call.";
/// The answer to a call that was decided too early.
pub(super) const TOO_EARLY: &str = "Nothing done: you decided this before the last thing you were told of your work. Look at the \
     newest picture and go by that.";
/// A turn of the model's that ended without a call is followed up after this long: it may go on by
/// itself, or the user speak.
const QUIET: Duration = Duration::from_secs(2);
/// And one that was sent something and has answered nothing, after this long: the time a
/// turn-based model has to begin its reply.
const NO_ANSWER: Duration = Duration::from_secs(20);

/// What the model knows of its work, in the session that is open.
#[derive(Default)]
pub(super) struct Work {
    /// It was told what the work is.
    told: bool,
    /// It hears what is new at once, whatever it is at.
    now: bool,
    /// It asked the user this.
    asked: Option<String>,
    /// It stopped the one it had let act: that the right is its own again is no news.
    stopped: bool,
    /// When something came from it last, or went to it.
    last: Option<Instant>,
}

/// Which calls were decided before the model was told the last thing that counts: those of the
/// reply that was under way then, and those that came sooner than it can have answered.
pub(super) struct Before {
    reply: Option<u64>,
    until: Instant,
}

impl Before {
    pub(super) fn has(&self, reply: u64, arrived: Instant) -> bool {
        self.reply == Some(reply) || arrived < self.until
    }
}

/// How the model says its work stands.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Stands {
    state: String,
    text: String,
}

impl On {
    /// Whether it has work, or had it last and there may be something to tell of that.
    pub(super) fn minds_its_work(&self) -> bool {
        self.work.is_some() || self.claims.is_some()
    }

    /// Sends a turn the model answers.
    pub(super) fn turn(&mut self, text: String) {
        self.owes = true;
        // A session that has ended says so itself (`LiveOut::Ended`).
        let _ = self.link.input.send(LiveIn::Text(text));
    }

    /// Where the model's turns stand after `event`.
    pub(super) fn minds(&mut self, event: &LiveOut, now: Instant) {
        match event {
            LiveOut::Audio { reply, .. }
            | LiveOut::Said { reply, .. }
            | LiveOut::ToolCall { reply, .. }
            | LiveOut::Looked { reply, .. } => self.reply = Some(*reply),
            LiveOut::ReplyEnded { reply, cut } => {
                self.reply = self.reply.filter(|under_way| under_way != reply);
                self.owes &= *cut;
            }
            LiveOut::Heard(_) => {}
            _ => return,
        }
        if let Some(work) = &mut self.work {
            work.last = Some(now);
        }
    }

    /// What the model decided on so far, and has not come yet, came too early.
    fn too_early(&mut self) {
        self.before = Some(Before {
            reply: self.reply,
            until: Instant::now() + UNSEEN,
        });
    }
}

impl Session {
    pub(in crate::session) fn is_live(&self, i: usize) -> bool {
        self.live_mode.agent == Some(i)
    }

    /// Whether a task can be begun: a turn-based agent does it, or the Live agent as a member.
    pub(in crate::session) fn takes_tasks(&self) -> bool {
        let live = self
            .live_mode
            .agent
            .filter(|_| self.members.live().is_some());
        self.config.ordinary_input()
            || !self.config.read_only() && live.is_some_and(|i| self.agents[i].config.may_act)
    }

    /// Whether it hands work to another, with `delegate`: the user's, which begins a task, or, at
    /// work, some of its own.
    pub(super) fn live_hands_over(&self, config: &LiveConfig) -> bool {
        !config.alone && self.takes_tasks()
            || (self.members.live()).is_some_and(|own| own.behind.is_some())
    }

    /// Whether the Live agent acts for the work it was given.
    pub(in crate::session) fn live_acts(&self) -> bool {
        self.members.on()
            && self.running()
            && self.live_mode.agent.is_some_and(|i| self.acts_now(i))
    }

    /// Whether it has work that does not stand still.
    pub(super) fn live_works(&self) -> bool {
        self.live_has_work() && self.running()
    }

    pub(in crate::session) fn live_has_work(&self) -> bool {
        let agent = self.live_mode.agent;
        agent.is_some_and(|i| self.members.work_of(i).is_some())
    }

    fn running(&self) -> bool {
        let state = self.task.as_ref().map(|task| task.state);
        matches!(state, Some(TaskState::Running | TaskState::Watching { .. }))
    }

    /// The work it gave to the one behind it, while that is under way.
    fn live_gave(&self) -> Option<u64> {
        let work = self.members.work_of(self.live_mode.agent?)?;
        self.members.given_by(work).first().copied()
    }

    /// Whether what it would do now is to wait: another has the right to act for now, by somebody else's
    /// word than its own, or the task stands still.
    pub(super) fn live_is_to_wait(&self) -> bool {
        let agent = self.live_mode.agent.filter(|_| self.live_has_work());
        !self.live_acts()
            && self.live_gave().is_none()
            && agent.is_some_and(|i| self.members.given_the_right(i))
    }

    /// What a call that is to wait is told instead, when only the user it talks with can end that.
    pub(super) fn live_is_paused(&self) -> Option<&'static str> {
        let front = self.live_mode.on.as_ref().is_some_and(|on| on.front);
        (front && self.paused()).then_some(PAUSED)
    }

    /// Why its actions do not run, when it has work and not the right to act, or that still while those
    /// it worked for have not said yet who goes on.
    pub(super) fn live_may_not_act(&self) -> Option<&'static str> {
        let agent = self.live_mode.agent?;
        match (self.live_has_work(), self.live_acts()) {
            (true, false) => {}
            (false, true) => {
                return Some(
                    "it is not settled yet how your work goes on. Wait until you are told.",
                );
            }
            _ => return None,
        }
        // Had it been lent by somebody else, the call would wait.
        Some(match self.members.given_the_right(agent) {
            true => {
                "the working agent has the mouse and the keyboard. Wait until you are told what \
                 came of its job, or stop it first with `delegate`."
            }
            false => {
                "your work came without the mouse and the keyboard: others use them. Look, and \
                 say what you see that matters."
            }
        })
    }

    /// Whether those it works for have not heard yet what came of its last call, for they may
    /// change what it is to do; or the user is asked something, and needs the mouse and the keyboard
    /// to answer.
    pub(super) fn live_waits_to_act(&self) -> bool {
        self.live_mode.agent.is_some_and(|i| {
            self.live_acts() && (!self.members.may_be_asked(i) || self.waits_for_an_answer(i))
        })
    }

    // ---- the session for it ----

    /// What a session is set up with when its model may be given work.
    pub(super) fn live_can_be_given_work(&self, setup: &mut LiveSetup, direct: bool) {
        let Some(own) = self.members.live() else {
            return;
        };
        setup.instructions.push_str(
            "\n\nWork. The app may give you work: a task of the user's, or your part of one. What \
             it writes to you begins with `[From the app`; nobody hears it, and you never read it \
             aloud. ",
        );
        // One rule at a time: with somebody behind it, that it does all by itself is not said.
        setup.instructions.push_str(match (direct, own.behind.is_some()) {
            (true, false) => {
                "Until that work is finished you go on by yourself, one call of `act` after \
                 another, however many it takes: look at what came of each before the next. Do \
                 not stop to say what you will do. "
            }
            (true, true) => {
                "Until that work is finished you go on. A part of it that takes more than a call or \
                 two you hand to the working agent with `delegate`, and go on when you are told what \
                 came of it; what is short you do yourself, and look at what came of each call before \
                 the next. Do not stop to say what you will do. "
            }
            (false, true) => {
                "A long part of it you can hand to the working agent with `delegate`, and go on \
                 when you are told what came of it. "
            }
            (false, false) => "",
        });
        setup.instructions.push_str(
            "When the work is finished, call `work` with state `done`; when it cannot be done, \
             with `failed`. Nobody goes on with the task before you have, and where you are told \
             to write `done`, this call is meant. When only the user can tell you what you need, \
             call `work` with state `ask`.",
        );
        setup.tools.push(LiveTool {
            name: TOOL.into(),
            description: "Says how the work the app gave you stands: `done` when it is finished, \
                          `failed` when it cannot be done, `ask` when you need the user's answer \
                          to go on, `go_on` when it is paused and the user says that it goes on."
                .into(),
            parameters: json!({
                "type": "OBJECT",
                "properties": {
                    "state": {"type": "STRING", "enum": ["done", "failed", "ask", "go_on"]},
                    "text": {
                        "type": "STRING",
                        "description": "done: what came of it, with the answer when the user \
                                        asked for one. failed: why. ask: the question. go_on: \
                                        what the user said."
                    }
                },
                "required": ["state", "text"]
            }),
            blocking: true,
        });
    }

    /// The Live agent has work and no session is open, or one that was opened for its work and the
    /// task is over.
    pub(in crate::session) fn live_tends(&mut self) {
        let Some(agent) = self.live_mode.agent.filter(|_| self.members.on()) else {
            return;
        };
        match &self.live_mode.on {
            Some(on) if !on.front && !self.live() => self.live_off(LivePhase::Off, None),
            None if self.live_works() => {
                if let Err(why) = self.live_begins(None, None) {
                    let work = self.members.work_of(agent).expect("it works");
                    self.work_ends(work, Done::no(why));
                }
            }
            _ => {}
        }
    }

    /// The user turns Live on while a session is open for its work: it is theirs from here on.
    pub(super) fn live_to_the_front(&mut self, start: &LiveStart) {
        let on = self.live_mode.on.as_mut().expect("the caller saw it");
        let text_only = start.text_only;
        on.front = true;
        on.text_only = text_only;
        on.by_client = start.by_client;
        self.record(json!({"kind": "live", "event": "to_the_front", "text_only": text_only}));
        self.live_state(LivePhase::Connecting, None);
    }

    /// The session cannot go on, for `why`, and with it the work of its model.
    pub(super) fn live_breaks(&mut self, why: Wording) {
        self.live_off(LivePhase::Error, Some(why.clone()));
        let agent = self.live_mode.agent.expect("its session was open");
        if let Some(work) = self.members.work_of(agent) {
            self.work_ends(work, Done::no(why));
        }
    }

    // ---- what becomes of its work ----

    /// It was given work.
    pub(in crate::session) fn live_takes(&mut self) {
        let Some(on) = self.live_mode.on.as_mut() else {
            return;
        };
        on.work = Some(Work::default());
        on.claims = None;
        // It is told of the task as its own.
        on.told.drops_notes();
        // Only the user's words undo a stop, and no work is given without them. What the model
        // decided before them is no part of it.
        if on.stopped.take().is_some() {
            self.live_anew();
        }
    }

    /// What its calls have at the gate is taken back, and those that wait for somebody's word are
    /// answered with `why`. What they have ready is void with the work it was decided for
    /// (`act.rs`).
    pub(in crate::session) fn live_void(&mut self, why: &str) {
        let open = |id: &String| {
            let track = self.world.actions.get(id);
            track.is_some_and(|track| track.fin.is_none())
        };
        let calls = self.live_mode.on.iter().flat_map(|on| &on.calls);
        let sent: Vec<String> = calls
            .filter(|call| match &call.state {
                CallState::Sent(sent) => sent.iter().any(|(id, _)| open(id)),
                _ => false,
            })
            .map(|call| call.reply_id.clone())
            .collect();
        for reply_id in sent {
            self.send(CoreMessage::Cancel(Cancel {
                target: CancelTarget::Reply { reply_id },
            }));
        }
        self.live_unsent(&format!("{why}."), |state| {
            matches!(state, CallState::Consulting | CallState::Parked)
        });
    }

    /// Nor is what its model has decided on by now, whenever that comes.
    pub(in crate::session) fn live_anew(&mut self) {
        let stays_open = self.members.live().is_some_and(|own| own.stays_open);
        let Some(on) = self.live_mode.on.as_mut() else {
            return;
        };
        let under_way = on.owes || on.reply.is_some() || on.unanswered || !on.calls.is_empty();
        if let Some(work) = on.work.as_mut() {
            work.now = true;
        }
        if !under_way {
            return;
        }
        if stays_open || !on.link.ready {
            on.too_early();
        } else if let Err(why) = self.live_reopen() {
            self.live_breaks(why);
        }
    }

    /// Another agent wrote it a note. Where one that is asked round after round has that with its
    /// next request, this one goes on by itself: it is told at once, and what it has decided on
    /// without it is not done.
    pub(in crate::session) fn live_hears_a_note(&mut self) {
        let Some(on) = self.live_mode.on.as_mut() else {
            return;
        };
        if let Some(work) = on.work.as_mut() {
            work.now = true;
        }
        on.too_early();
    }

    /// Its work is over; unless it said so itself, its model does not know.
    pub(in crate::session) fn live_work_over(&mut self) {
        let own = self.live_mode.agent.expect("it had work");
        self.agents[own].mind.mail.drops_all();
        let on = self.live_mode.on.as_mut();
        if on.is_some_and(|on| on.work.take().is_some()) {
            self.live_anew();
        }
    }

    /// The right to act is its own, for the `first` time or again.
    pub(in crate::session) fn live_has_the_hand(&mut self, first: bool) {
        let Some(on) = self.live_mode.on.as_mut() else {
            return;
        };
        let Some(work) = on.work.as_mut().filter(|work| work.told) else {
            return;
        };
        // The newest picture goes up before the words that name it.
        on.frame_sent = None;
        if std::mem::take(&mut work.stopped) {
            return;
        }
        work.now = true;
        // A model that waits for a call's result has decided on nothing else.
        if on.calls.is_empty() {
            on.too_early();
        }
        if first {
            let own = self.live_mode.agent.expect("Live is on");
            let note = "You have the mouse and the keyboard for it now.";
            self.tell(Whom::Agent(own), note);
        }
    }

    /// The paused task goes on, as the user wants it to.
    pub(in crate::session) fn live_resumed(&mut self) {
        let has_work = self.live_has_work();
        if let Some(on) = self.live_mode.on.as_mut().filter(|_| has_work) {
            on.stopped = None;
        }
        self.live_has_the_hand(false);
    }

    // ---- what its model is told ----

    /// Tells the model of its work: what it is, what is new, and, when it has fallen silent, that
    /// the work is still its own. Returns when to look again.
    pub(super) fn live_tells_of_the_work(&mut self, now: Instant) -> Option<Instant> {
        let agent = self.live_mode.agent?;
        if !self.live_works() || self.screen_hidden() {
            return None;
        }
        let (acts, waits) = (self.live_acts(), self.live_is_to_wait());
        let gave = self.live_gave().is_some();
        let looks = !acts && self.members.may_be_asked(agent) && self.is_to_look(agent);
        let user = self.task.as_ref().expect("it works").user.len();
        let own = &self.agents[agent];
        let said = user > own.mind.seen_user;
        let news = !own.mind.mail.is_empty();
        let on = self.live_mode.on.as_mut()?;
        let work = on.work.as_mut()?;
        // It is shown the screen first.
        if !on.link.ready || on.seen.is_none() {
            return None;
        }
        let talks = on.user_speaking || on.speaking.is_some();
        if self.members.looks_on(agent) {
            if looks && !talks && !on.owes && on.calls.is_empty() {
                let first = !std::mem::replace(&mut work.told, true);
                self.live_looks_on(agent, first);
            }
            return None;
        }
        if !work.told {
            if talks {
                return None;
            }
            work.told = true;
            work.now = false;
            let text = self.live_work_text(agent, acts);
            self.live_works_on(agent, text);
            return None;
        }
        if waits && !said {
            return None;
        }
        let parked = |call: &mut Pending| matches!(call.state, CallState::Parked);
        let parked: Vec<Pending> = on
            .calls
            .extract_if(.., |call| !waits && parked(call))
            .collect();
        if !parked.is_empty() {
            for call in parked {
                let why = "it was not your turn to act when you wrote this. Now it is: look at the \
                           newest picture and go on.";
                self.live_answer(&call, format!("Nothing ran: {why}"));
            }
            return None;
        }
        if said || work.now && !talks {
            work.now = false;
            if said {
                work.asked = None;
                on.too_early();
            }
            let text = self.live_news(agent);
            self.live_works_on(agent, text);
            return None;
        }
        if talks || !on.calls.is_empty() {
            return None;
        }
        if news && !on.owes {
            let text = self.live_news(agent);
            self.live_works_on(agent, text);
            return None;
        }
        if !acts {
            if looks && !on.owes {
                self.looks_now(agent);
                self.agents[agent].mind.next = When::Rest;
                let text = "Look at the newest picture: say what matters for your work, or call \
                            `work` when it is finished.";
                self.live_works_on(agent, format!("{HEAD}\n{text}"));
            }
            return None;
        }
        // It may wait for what comes of that, though it has the right to act itself.
        if gave {
            return None;
        }
        let within = if on.owes { NO_ANSWER } else { QUIET };
        let due = work.last.unwrap_or(now) + within;
        if now < due {
            return Some(due);
        }
        if !self.live_came_to_nothing("gave no command") {
            let text = "Your work is not finished: go on with it. When it is, call `work`.";
            self.live_works_on(agent, format!("{HEAD}\n{text}"));
        }
        None
    }

    /// It only looks on, and is to look now: it is told what the others do, the `first` time and
    /// in a session opened anew, and what they did and heard since.
    fn live_looks_on(&mut self, agent: usize, first: bool) {
        self.before_request(agent);
        self.looks_now(agent);
        self.agents[agent].mind.next = When::Rest;
        let text = match first {
            true => self.live_work_text(agent, false),
            false => HEAD.to_string() + &self.live_user_said(agent) + &self.live_told_since(agent),
        };
        const LOOK: &str = "Look at the newest picture, and say in a few words what those who do \
                            the work should know. When there is nothing, say nothing.";
        self.live_works_on(agent, format!("{text}\n{LOOK}"));
    }

    /// A turn for the model, on its work.
    fn live_works_on(&mut self, agent: usize, text: String) {
        self.agents[agent].mind.seen_user = self.task.as_ref().map_or(0, |task| task.user.len());
        self.live_send_list("work");
        let on = self.live_mode.on.as_mut().expect("the caller saw it");
        if let Some(work) = on.work.as_mut() {
            work.last = Some(Instant::now());
        }
        on.turn(text.clone());
        self.record(json!({"kind": "live", "event": "work", "text": text}));
    }

    /// What the work is, whole: also what was said and instructed since it was given, for a session
    /// opened anew.
    fn live_work_text(&mut self, agent: usize, acts: bool) -> String {
        let task = self.task.as_ref().expect("work is for a task");
        let mut text = format!("{HEAD}\nThe user's task: {}", task.text);
        for said in &task.user {
            text.push_str(&format!("\nThe user said since: {said}"));
        }
        text.push_str(self.memory_not_for_this_work());
        let (part, instructed) = self.part_of(agent).expect("it has work");
        let looks_on = self.members.looks_on(agent);
        if let Some(part) = part.filter(|_| looks_on) {
            text.push_str(&format!("\nWhat the others do of it now: {part}"));
        } else if let Some(part) = part {
            text.push_str(&format!(
                "\nYour part of it: {part}\nCall `work` as soon as your part is finished: others \
                 do the rest."
            ));
        }
        for words in instructed {
            text.push_str(&format!("\nYou were instructed since: {words}"));
        }
        if looks_on {
            text.push_str(
                "\nYou only look on while they do it: the mouse and the keyboard are theirs, and \
                 there is nothing for you to finish, so do not call `work`.",
            );
            return text + &self.live_told_since(agent);
        }
        if !acts {
            text.push_str("\nYou do not have the mouse and the keyboard for it now.");
        } else if self.rules().kept_to_its_list {
            let list = self.list_text(true, false, false);
            text.push_str(&format!("\n{LIST}\n{}\n{list}", goals::GRAMMAR));
        }
        text.push_str(
            "\nSome of it may be done already: look at the newest picture, and go on from there.",
        );
        text + &self.live_told_since(agent)
    }

    /// What is new for the model.
    fn live_news(&mut self, agent: usize) -> String {
        let said = self.live_user_said(agent);
        HEAD.to_string() + &said + &self.live_told_since(agent) + "\nGo on with your work."
    }

    /// What the user said since it was told last, each on a line.
    fn live_user_said(&self, agent: usize) -> String {
        let seen = self.agents[agent].mind.seen_user;
        let task = self.task.as_ref().expect("work is for a task");
        let said = task.user.iter().skip(seen);
        said.map(|said| format!("\nThe user says: {said}"))
            .collect()
    }

    /// What others told it, and what it is to know, each on a line; it is told once.
    fn live_told_since(&mut self, agent: usize) -> String {
        let mail = &mut self.agents[agent].mind.mail;
        let (told, token) = mail.take();
        mail.told(token);
        let inbox = told.inbox.iter();
        let inbox = inbox.map(|(by, text)| format!("\n`{by}` tells you: {text}"));
        let notes = told.notes.iter().map(|note| format!("\n{note}"));
        inbox.chain(notes).collect()
    }

    /// What it is told while it goes from call to call goes in just before a call's result, unless
    /// it is about to be told at once.
    pub(super) fn live_tells_before_the_result(&mut self) {
        let on = self.live_mode.on.as_ref();
        let waits = on.is_some_and(|on| on.work.as_ref().is_some_and(|work| !work.now));
        let agent = self.live_mode.agent.filter(|_| waits && self.live_works());
        let Some(agent) = agent else {
            return;
        };
        let news = self.live_told_since(agent);
        let on = self.live_mode.on.as_mut();
        if let Some(on) = on.filter(|_| !news.is_empty()) {
            let text = format!("{HEAD}{news}");
            let _ = on.link.input.send(LiveIn::Note(text.clone()));
            self.record(json!({"kind": "live", "event": "note", "say": false, "text": text}));
        }
    }

    // ---- what its model does ----

    /// The model said how its work stands.
    pub(super) fn live_says_how_it_stands(&mut self, call: Pending, arguments: &str) {
        let Stands { state, text } = serde_json::from_str(arguments).unwrap_or_default();
        let text = text.trim().to_string();
        self.record(json!({
            "kind": "live", "event": "stands", "call": call.call, "state": state, "text": text,
        }));
        let agent = self.live_mode.agent.expect("Live is on");
        let Some(work) = self.members.ends(agent) else {
            let why = match self.members.looks_on(agent) {
                true => "You only look on: there is nothing to finish. Go on looking.",
                false => "You have no work to say this of.",
            };
            return self.live_answer(&call, why.into());
        };
        let done = match state.as_str() {
            "done" => Done::yes(text),
            "failed" => Done::no(text),
            "ask" => return self.live_asks_the_user(&call, text),
            "go_on" => return self.live_says_it_goes_on(call, text),
            _ => {
                return self.live_answer(&call, "`state` is done, failed, ask or go_on.".into());
            }
        };
        let checked = done.ok && (self.checker.is_some() || self.members.checked(agent));
        let on = self.live_mode.on.as_ref().expect("its session's event");
        let answer = match (on.front, checked) {
            (true, false) => "Noted: this work is over. Tell the user in a few words.",
            (false, false) => "Noted: this work is over.",
            (true, true) => {
                "Noted. It is being looked at whether the work is finished: do not tell the user \
                 that it is before you are told."
            }
            (false, true) => "Noted. It is being looked at whether the work is finished.",
        };
        self.live_answer(&call, answer.into());
        let on = self.live_mode.on.as_mut().expect("its session's event");
        on.work = None;
        on.wrote = Some(done.text.to_string());
        on.claims = checked.then(|| done.text.to_string());
        on.too_early();
        self.work_ends(work, done);
    }

    /// The model heard the user say that the paused work goes on, in the words `text`: they are read
    /// as those are that it hands over with `delegate`.
    fn live_says_it_goes_on(&mut self, mut call: Pending, text: String) {
        if !self.paused() {
            let answer = "Your work is not paused: go on with it.";
            return self.live_answer(&call, answer.into());
        }
        let on = self.live_mode.on.as_mut().expect("its session's event");
        if on.stopped.is_some() {
            let answer = "Nothing done: the user has said nothing since your work was paused.";
            return self.live_answer(&call, answer.into());
        }
        let owner = call.reply_id.clone();
        call.state = CallState::Judging;
        on.calls.push(call);
        self.said_to_paused(text, Some(owner));
    }

    /// The model asks the user, who sees the question; the task stands still until they answer, as
    /// it does for any agent's `ask`.
    fn live_asks_the_user(&mut self, call: &Pending, text: String) {
        let agent = self.live_mode.agent.expect("Live is on");
        self.agent_did(agent, || Did::Asked(text.clone()));
        let on = self.live_mode.on.as_mut().expect("its session's event");
        on.wrote = Some(text.clone());
        if let Some(work) = on.work.as_mut() {
            work.asked = Some(text.clone());
        }
        let goes_on = self.rules().goes_on_alone;
        let task = self.task.as_mut().expect("work is for a task");
        let answer = if goes_on {
            task.asks_in_words(text.clone());
            "The user sees it. Go on with what does not need their answer."
        } else {
            task.state = TaskState::WaitingUser;
            task.waiting_since = Some(Instant::now());
            "The user sees it. Wait: their answer comes to you."
        };
        self.shows(text.clone(), Step::Ask { text });
        self.live_answer(call, answer.into());
    }

    /// The user said something aloud. When its model had asked them, that is the answer, which it
    /// has heard itself: the task goes on.
    pub(super) fn live_is_answered(&mut self) {
        let work = self.live_mode.on.as_mut().and_then(|on| on.work.as_mut());
        let Some(asked) = work.and_then(|work| work.asked.take()) else {
            return;
        };
        let task = self.task.as_mut().expect("work is for a task");
        task.questions.retain(|question| *question != asked);
        if task.state == TaskState::WaitingUser {
            self.goes_on();
        }
    }

    /// The lines of `commands` that are for the list of a persistent task are carried out, and what
    /// became of each goes to the call's answer. Returns the others.
    pub(super) fn live_keeps_the_list(
        &mut self,
        call: &mut Pending,
        commands: Vec<String>,
    ) -> Vec<String> {
        let for_the_list = |line: &String| {
            match what_is(line, Where::Call, |family| self.has(family)) {
                Line::Command(Family::List) => true,
                // The plan does what it reads of these, and says why it does not do the others.
                Line::Command(
                    Family::Common
                    | Family::Jobs
                    | Family::Memory
                    | Family::Page
                    | Family::Watch
                    | Family::Consult,
                )
                | Line::Nothing
                | Line::Prose
                | Line::NotHere(..) => false,
            }
        };
        let on = self.live_mode.on.as_ref().expect("its session's event");
        let Some(seen) = on.seen.clone().filter(|_| self.rules().kept_to_its_list) else {
            return commands;
        };
        let (lines, others): (Vec<_>, Vec<_>) = commands.into_iter().partition(for_the_list);
        let agent = self.live_mode.agent.expect("Live is on");
        let mut run = self.live_run(call, seen);
        for line in lines {
            self.item(agent, &mut run, &line);
        }
        let became = run.cmds.into_iter().map(|cmd| {
            let became = match cmd.what {
                What::Listed(number) => format!("it is on the list already, as item {number}"),
                What::Bad(why) => format!("not done: {why}"),
                _ => "done".into(),
            };
            format!("`{}` -> {became}", cmd.line)
        });
        call.unsent.extend(became);
        if run.listed {
            self.live_moved_on();
        }
        others
    }

    /// Its model hands `job`, a part of its own work, to the member behind it, or something more
    /// to know for the one it handed over; or it stops that. Returns the answer.
    pub(super) fn live_gives_work(&mut self, job: Option<&str>, stop: bool) -> String {
        let agent = self.live_mode.agent.expect("Live is on");
        let work = self.members.work_of(agent).expect("the caller saw it");
        let behind = self.members.live().and_then(|own| own.behind.clone());
        let Some(behind) = behind else {
            return "Nothing done: this work is yours, and nobody is there to hand it to. Do it \
                    yourself with `act`."
                .into();
        };
        let gave = self.live_gave();
        // What it has not, it cannot lend: the other looks then, as it does itself.
        let hand = self.members.given_the_right(agent);
        let with = if hand {
            With::RightToAct
        } else {
            With::Nothing
        };
        if stop {
            return match gave {
                Some(job) => {
                    let on = self.live_mode.on.as_mut().expect("its session's event");
                    if let Some(work) = on.work.as_mut() {
                        work.stopped = hand;
                    }
                    self.work_ends(job, Done::no("it was stopped"));
                    "The working agent's job is stopped: the rest of your work is yours again."
                        .into()
                }
                None => "No job is under way.".into(),
            };
        }
        let Some(job) = job else {
            return "Nothing done: give `job`, or `stop` as true.".into();
        };
        let words = |text: String, by: &str, instructs| Words {
            text,
            by: By::Member(by.into()),
            instructs,
        };
        let own = self.agents[agent].config.name.clone();
        // Who may act now, and who is asked, is seen to with what comes in next.
        self.after(Duration::ZERO, Timer::Tick);
        if let Some(gave) = gave {
            return match self.hears(gave, words(job.into(), &own, true)) {
                Some(why) => format!("Nothing done: {why}."),
                None if self.cli_asks(gave) => "Not passed on yet: the user is asked first. You \
                                                are told if they do not say yes."
                    .into(),
                None => "Passed on to the working agent.".into(),
            };
        }
        let on = self.live_mode.on.as_ref().expect("its session's event");
        let (front, talk) = (on.front, talk_for_the_job(&on.talk, &on.own.lines));
        let id = self.members.next_job();
        let told = Arc::new(Told::new());
        self.gives(work, id, behind, Goal::new(job), with, told.clone());
        if let Some(done) = told.came() {
            return format!("Nothing done: {}.", done.text);
        }
        if let Some(talk) = talk {
            self.hears(id, words(talk, &own, false));
        }
        let (mut answer, tell) = match self.cli_asks(id) {
            true => (
                "The user is asked first, and the working agent begins once they say yes. You are \
                 told what they say, and what comes of it."
                    .to_string(),
                "to answer the question on the screen",
            ),
            false => (
                "The working agent has begun. You are told what comes of it, and go on with your \
                 work then."
                    .to_string(),
                "that it is being done",
            ),
        };
        if front {
            answer.push_str(&format!(" Tell the user in a few words {tell}."));
        }
        answer
    }

    /// What its model is told of a step of a task when it has work of its own. Returns whether that
    /// is all: nobody talks with it, the step is its own, or it is told here.
    pub(super) fn live_knows(&mut self, step: &Step) -> bool {
        let has_work = self.live_has_work();
        let own = |id: &String| {
            let track = self.world.actions.get(id);
            track.is_some_and(|track| self.is_live(track.agent))
        };
        let own = match step {
            Step::Action { action_id, .. } | Step::Result { action_id, .. } => own(action_id),
            _ => false,
        };
        let Some(on) = self.live_mode.on.as_mut().filter(|on| on.front) else {
            return true;
        };
        if let Step::Start { .. } = step {
            on.claims = None;
        }
        match step {
            Step::End { text, .. } if on.claims.as_deref() == Some(text.as_str()) => {
                self.live_is_to_say(format!("Your work is finished: {text}"));
                true
            }
            Step::Ask { text } => on.wrote.as_ref() == Some(text),
            Step::End { text, .. } => on.wrote.as_deref() == Some(text.as_str()),
            Step::Resume {} => has_work,
            Step::Pause {
                by, text, limit, ..
            } if has_work => {
                let goes_on = match limit {
                    Some(_) => ONLY_THE_USER,
                    None => {
                        "It goes on when the user says so. Answer a \
                         question of theirs yourself. Only when they say that they want it to go \
                         on, or what is to be done, call `work` with state `go_on`; when you \
                         cannot tell, ask them whether it is to go on."
                    }
                };
                self.live_paused(*by, format!("Your work is paused: {text} {goes_on}"));
                true
            }
            _ => own,
        }
    }

    /// It came to nothing once more, in what way `what` says. As often in a row as ends any
    /// member's work ends its own; returns whether it did.
    pub(super) fn live_came_to_nothing(&mut self, what: &str) -> bool {
        let agent = self.live_mode.agent.expect("Live is on");
        let Some(id) = self.members.work_of(agent) else {
            return false;
        };
        let ran = self.task_ran();
        let retry = &mut self.agents[agent].mind.retry;
        retry.after(Trouble::Nothing, Who::Main, ran);
        let most = self.config.retry.in_a_row;
        if retry.in_a_row() < most {
            return false;
        }
        let why = format!("The model {what} {most} times in a row.");
        self.work_ends(id, Done::no(why));
        true
    }

    /// An action of its went to the gate, or the user speaks: a turn for them is none that the work
    /// was left out of.
    pub(super) fn live_moved_on(&mut self) {
        if let Some(agent) = self.live_mode.agent {
            self.agents[agent].mind.retry.moved();
        }
    }

    /// What a call of its set off is known: that is a round of its work.
    pub(super) fn live_round_over(&mut self, reply_id: &str, actions: &[(String, String)]) {
        let agent = self.live_mode.agent.expect("Live is on");
        let cmds = actions.iter().map(|(id, line)| Cmd {
            line: line.clone(),
            what: What::Action(id.clone()),
        });
        self.agents[agent].mind.last = Some(Last {
            reply_id: reply_id.into(),
            who: Who::Main,
            cmds: cmds.collect(),
            cut: None,
            noted: false,
            weighed: true,
            ended: Instant::now(),
            reported: false,
            told: false,
            prepared: false,
        });
        self.count_reply(agent);
    }

    /// A turn of the model's ended in which it said `words`: those it works for hear them.
    pub(super) fn live_said_at_work(&mut self, words: &str) {
        let agent = self.live_mode.agent.expect("Live is on");
        if self.live_works() && !words.trim().is_empty() {
            self.agent_did(agent, || Did::Said(words.trim().into()));
        }
    }

    /// What a turn of its cost goes to the task's books when it was for the task.
    pub(super) fn live_work_spent(&mut self, cost: f64) {
        let agent = self.live_mode.agent.expect("Live is on");
        if let Some(task) = self.task.as_ref().filter(|_| self.live_has_work()) {
            let of = json!({"agent": self.agents[agent].config.name, "task": task.id});
            self.books_spent(&of, cost);
        }
    }
}
