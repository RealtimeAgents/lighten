//! Live mode: the loop of an agent whose model is a live session ([`crate::LiveConfig`]).
//!
//! Between the shell's `live.start` and `live.stop` the session keeps one [`LiveSession`] of the
//! agent's model open: the microphone goes up as it comes, the newest frame at most once a
//! second, and the model's voice and both sides' words go to the shell. The model acts through
//! one tool; each of its actions goes to the gate like any other ([`Session::dispatch`]), on the
//! frame the model was last shown, and the tool's response is what became of them.
//!
//! With the working agent (the default; [`crate::LiveConfig::alone`] turns it off) the model has
//! a second tool, `delegate`: it hands a job of many steps to the session's turn-based agents,
//! as a task like any other, and goes on talking. While that task is under way the right to act
//! is its agents' and the Live agent's own actions are refused; the task's steps come to the
//! model as notes it does not speak of, and what the task's agent asks the user and how the
//! task ended as text it says once; while the user speaks the shell holds the task's next
//! action back ([`ra_protocol::LiveHold`]) until the model has passed their words on or stopped
//! the task, or two seconds have gone by after they finished.
//!
//! Who decides what, measured on the real API: the provider hears the user itself and cuts its own
//! reply about 0.2 s after they begin; the shell's own detection is sooner, so its word drops the
//! queued voice at once. The tool is declared blocking, so the provider takes a pending call back
//! when the user speaks, and such a call is answered never.

use std::collections::{HashSet, VecDeque};
use std::time::Duration;

use bytes::Bytes;
use ra_commands::{Command, Points, Space, parse};
use ra_model::{LiveIn, LiveOut, LiveSession, LiveSetup, LiveTool, Observation};
use ra_protocol::{
    Action, Cancel, CancelTarget, Changed, CoreMessage, FrameId, Geometry, LiveAction, LiveAudio,
    LiveDrop, LiveHold, LiveMic, LivePhase, LiveStart, LiveState, LiveUsage, LiveWords, Micros,
    Reason, ReceiptStatus, RefusedReason, Speaker,
};
use ra_words::{Wording, say};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedSender;
use tokio::task::AbortHandle;
use tokio::time::Instant;

use super::action::effect::Screen;
use super::budget_used_up;
use super::request::shown;
use super::request::tell::{Note, Onlooker, Whom};
use super::screen::looks::{Look, Wanted};
use super::screen::working::Working;
use super::screen::zoom::For;
use super::task::breaks::Break;
use super::task::memory;
use super::user::switches::Switch;
use super::{Inner, Seen, Session, TaskState, Timer};
use crate::instant::stops;
use crate::live::usual::COMMANDS;
use crate::live::{ACT, Called, Cx, Do, HAND_OVER, Happened, Now, POLICY, Talks};
use crate::locate::Want;
use crate::progress::Progress;
use crate::round::Policy;
use crate::{StoppedBy, Taken, prompt};

mod act;
mod list;
mod talk;
mod work;

pub use talk::Talk;

use act::Going;

/// What the model hears when it has ended its policy.
const STOPPED: &str = "stopped";
/// How long after a policy's wake, or after its tool's result, a reply that begins is not
/// played: the answer to a wake is the tool call, and the model sometimes says its thinking aloud.
const POLICY_SILENCE: Duration = Duration::from_secs(4);
/// The working agent is given this many of the conversation's last utterances at most, and
/// this many characters of them: a minute or two of talk, which is what "as we said" reaches
/// back to, and some 500 tokens, less than the screenshot each of its requests carries.
const TALK_LINES: usize = 12;
const TALK_CHARS: usize = 2000;
/// It is given this many of the last commands too that the model did itself for the same words.
const OWN_LINES: usize = 12;
/// So many characters of the user's last words come back with a tool's response.
const LAST_WORDS: usize = 60;
/// A frame goes up this often while the user speaks, the model speaks or an action is in
/// flight: the provider takes at most one a second.
const FRAME_ACTIVE: Duration = Duration::from_secs(1);
/// And this often otherwise.
const FRAME_IDLE: Duration = Duration::from_secs(3);
/// What the provider takes from a microphone.
const MIC_RATE: u32 = 16_000;
/// Words the provider reports this long after a stop were said after it: it reports what the
/// user said 0.85 s after they ended.
const HEARD_AFTER_STOP: Duration = Duration::from_millis(1500);
/// A call that comes sooner than this after a frame went up was decided before the model saw
/// that frame: the quickest the model answered anything was 0.45 s, and a tool call takes 1.1 to
/// 1.4 s.
const UNSEEN: Duration = Duration::from_millis(500);
/// A session opened from a handle that ends sooner than this after its opening is not opened
/// again: the next one would end the same way.
const REOPENED_FOR: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(super) struct LiveMode {
    /// The agent with `live`, when the configuration has one.
    pub(super) agent: Option<usize>,
    on: Option<On>,
    /// Counts the times Live was turned on, for the ids of its words and calls.
    starts: u64,
    /// Counts the sessions opened, so that a closed one's late events are told apart.
    links: u64,
    /// Counts the actions of its calls.
    lines: u64,
    /// When the timer that is under way goes off.
    timer: Option<Instant>,
    /// What the model was told as its last session was opened, as the records have it.
    told: Value,
}

impl LiveMode {
    pub(super) fn is_on(&self) -> bool {
        self.on.is_some()
    }

    /// When it was turned on.
    pub(super) fn began(&self) -> Option<Instant> {
        self.on.as_ref().map(|on| on.began)
    }

    /// Where it is told what it hears as the one that looks on.
    pub(super) fn looks_on(&mut self) -> Option<&mut Onlooker> {
        self.on.as_mut().map(|on| &mut on.told)
    }

    /// The first of its calls that waits for the right to act, by its reply.
    pub(super) fn call_waits(&self) -> Option<&str> {
        let waits = |call: &&Pending| matches!(call.state, CallState::Waiting { .. });
        let mut calls = self.on.iter().flat_map(|on| &on.calls);
        calls.find(waits).map(|call| &*call.reply_id)
    }

    /// Whether one of its calls is not over, whatever that does.
    pub(super) fn has_calls(&self) -> bool {
        self.on.as_ref().is_some_and(|on| !on.calls.is_empty())
    }

    /// Whether Live is on with the working agent, or at work itself: the tasks' steps are its
    /// notes.
    pub(super) fn follows(&self) -> bool {
        let on = self.on.as_ref();
        on.is_some_and(|on| on.back || on.front && on.minds_its_work())
    }
}

impl LiveMode {
    /// Live, off, for a session whose Live agent is `agent`.
    pub(super) fn of(agent: Option<usize>) -> Self {
        Self {
            agent,
            ..Self::default()
        }
    }
}

/// Live, while it is on.
struct On {
    n: u64,
    /// The user turned it on, hears it and sees how it stands; otherwise it was opened for its work
    /// alone (`live/work.rs`), and says nothing to anybody.
    front: bool,
    /// What the model knows of its work, while it has some.
    work: Option<work::Work>,
    /// What it last had the user read: a question, or what came of its work.
    wrote: Option<String>,
    /// What it said its finished work came to, where somebody else looks whether it is finished:
    /// the user is told once that is known. Until its next work.
    claims: Option<String>,
    /// The reply under way, once something of it came.
    reply: Option<u64>,
    /// It was sent something it answers, and has ended no turn since.
    owes: bool,
    /// What of its calls was decided too early to be carried out.
    before: Option<work::Before>,
    idle_off: Duration,
    /// Nothing is taken from the microphone ([`ra_protocol::LiveStart::text_only`]).
    text_only: bool,
    /// A client turned it on ([`ra_protocol::LiveStart::by_client`]).
    by_client: bool,
    /// Words typed for the user (`live_say`) not sent yet: the session was not ready.
    typed: Vec<String>,
    /// It has the working agent ([`crate::LiveConfig::alone`] is off).
    back: bool,
    /// The conversation's last utterances, oldest first: [`TALK_LINES`] at most.
    talk: Vec<Line>,
    /// The team's own Live, away from here while it is told something, and what it asks for.
    talks: Option<Box<dyn Talks>>,
    cx: Cx,
    /// Its code failed, for this reason: it is told nothing more, and Live goes off.
    failed: Option<Wording>,
    /// What stands above a note of its, and above what the model is to say.
    heads: [String; 2],
    /// The task whose steps it is told.
    job: Option<u64>,
    /// What it is to hear of that, and of what it is shown.
    told: Onlooker,
    /// The shell holds the job's next action back, for the team's own Live asked for it.
    hold: Option<Hold>,
    link: Link,
    /// The newest handle to go on from in a new session.
    handle: Option<String>,
    shown: LivePhase,
    /// [`Session::live_talk`].
    talk_of: Option<u64>,
    /// When someone last spoke or an action was last under way.
    activity: Instant,
    /// The shell hears the user.
    user_speaking: bool,
    /// The reply whose voice is coming.
    speaking: Option<u64>,
    /// The reply whose voice is not passed on: the user spoke over it.
    muted: Option<u64>,
    /// Voice went to the shell since the last drop.
    queued: bool,
    /// The user stopped the agents or took the machine over, until they speak again: what the
    /// model calls meanwhile it decided before, and none of it runs.
    stopped: Option<Stop>,
    /// The user has been heard, by the shell or by the provider, and the model has not answered
    /// since.
    unanswered: bool,
    /// The shell heard the user speak, and no words of it have come.
    unwritten: bool,
    /// What it has done itself for what the user asked last.
    own: Own,
    /// Counts utterances, the user's and the model's, for the ids of their words.
    utterances: u64,
    /// The id of the user's utterance being heard.
    heard: Option<String>,
    /// The reply being said and the id of its words.
    saying: Option<(u64, String)>,
    /// All the words of the reply being said, unless the user spoke meanwhile.
    aloud: Option<String>,
    calls: Vec<Pending>,
    next_call: u64,
    // Rig deduplicates on one socket only. A resumed conversation may replay a
    // previously answered or cancelled tool call on a different socket.
    seen_calls: HashSet<String>,
    /// The `policy` call whose change is being tried, with what its answer says when it
    /// goes in and how it begins when it does not.
    policy_call: Option<(Pending, &'static str)>,
    /// Wakes of the policy not sent yet: the session was not ready.
    policy_wakes: Vec<String>,
    /// One of them says that it is over, and not because the user stopped it.
    policy_over: bool,
    /// The model ends it itself.
    policy_known: bool,
    /// Until when a reply that begins is the answer to the policy's wake or to its tool's
    /// result, said by no one: it is neither played nor shown. The user speaking ends it.
    silent_until: Option<Instant>,
    /// The frame last passed on to the model: what its next action is made from.
    seen: Option<Basis>,
    /// The one passed on before it: what a call is made from that comes before the model can
    /// have seen `seen` ([`UNSEEN`]).
    seen_before: Option<Basis>,
    /// What the reply under way is made from, where the provider says so ([`LiveOut::Looked`]).
    looked: Option<Looked>,
    frame_sent: Option<Instant>,
    /// What the model was sent of the front window's controls.
    list: list::List,
    /// The newest frame's picture is not the one last passed on.
    changed: bool,
    input_tokens: u64,
    output_tokens: u64,
    cost_usd: Option<f64>,
    began: Instant,
    mic_bytes: u64,
    voice_bytes: u64,
    frames: u64,
}

/// One side's words in one utterance.
#[derive(Debug)]
struct Line {
    who: Speaker,
    id: String,
    text: String,
    /// Said since the task under way was paused.
    paused: bool,
}

/// The shell holds the task's next action back.
struct Hold {
    /// When it is let go on; `None` while the user speaks.
    until: Option<Instant>,
}

/// What the model handed over with `delegate`.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Handed {
    job: Option<String>,
    stop: bool,
}

/// The user's stop or take-over, while it holds.
struct Stop {
    at: Instant,
    /// It was a stop: the model's voice is not passed on either.
    silent: bool,
    /// The model has not answered what the user said before it: the words the provider reports
    /// until a turn of the model's has ended may be those, however late they come.
    owed: bool,
}

/// One session with the model.
struct Link {
    id: u64,
    input: UnboundedSender<LiveIn>,
    reader: AbortHandle,
    /// Set up: audio and frames go up.
    ready: bool,
    opened: Instant,
    /// Opened from a handle, to go on where another session ended.
    resumed: bool,
    /// The frames it was sent.
    frames: u64,
}

impl Link {
    /// Whether the session was opened from a handle less than [`REOPENED_FOR`] ago.
    fn just_reopened(&self, now: Instant) -> bool {
        self.resumed && now - self.opened < REOPENED_FOR
    }
}

/// What the model decides a reply on.
struct Looked {
    at: Instant,
    basis: Basis,
    /// It is the newest that went up, and stands for the same picture as long as nothing changes.
    newest: bool,
}

#[derive(Clone)]
pub(super) struct Basis {
    pub(super) id: FrameId,
    pub(super) geometry: Geometry,
    pub(super) captured_us: Micros,
    pub(super) sent_us: Micros,
    pub(super) received: Instant,
    /// The front window, with its controls when they were read on this frame's picture.
    pub(super) screen: Screen,
    /// The time of the controls' numbers on it ([`crate::Numbers::now`]).
    pub(super) numbers: u64,
}

impl Basis {
    pub(super) fn of(frame: &Seen) -> Self {
        Self {
            id: frame.meta.frame_id,
            geometry: frame.meta.geometry,
            captured_us: frame.meta.captured_us,
            sent_us: frame.sent_us,
            received: frame.received,
            screen: Screen::of(&frame.meta),
            numbers: frame.numbers,
        }
    }
}

/// What the model did itself, in conversation, since the user last said something or a task began.
#[derive(Default)]
struct Own {
    /// [`Now::acted`].
    acted: u32,
    /// [`Now::in_vain`].
    in_vain: u32,
    /// What became of each command, the last [`OWN_LINES`].
    lines: VecDeque<String>,
}

/// A tool call that waits for its response.
struct Pending {
    call: String,
    /// It acts for the work the agent was given.
    for_work: bool,
    /// The tool's name as the call gave it: the response repeats it.
    name: String,
    /// It is a call of [`ACT`], or a tool of the team's own that runs commands as that does: its result
    /// comes with the screen as they left it.
    acts: bool,
    /// What the gate and the records call the call's actions.
    reply_id: String,
    arrived: Instant,
    state: CallState,
    /// The lines that will not be sent any more, each with why, as the answer tells them.
    unsent: Vec<String>,
}

enum CallState {
    Consulting,
    /// The team's own Live was told of it, and has asked for nothing yet.
    Told,
    /// It would act, and is answered once its work goes on and it has the right to act.
    Parked,
    /// Words for a paused job, whose model reads them (`pause_talk.rs`).
    Judging,
    /// Its actions wait for the right to act.
    Waiting {
        going: VecDeque<Going>,
        // Earlier lines may have run before a mandatory check on the next one.
        sent: Vec<(String, String)>,
    },
    /// At the gate: each action's id and line.
    Sent(Vec<(String, String)>),
    /// It asked to see something (`screen/looks.rs`): each line, with its look or why there is none.
    Looking(Vec<(String, Result<Look, String>)>),
    /// Where some of its actions land is still being found (`locate.rs`).
    Locating(VecDeque<Going>),
}

/// What a call does, once its commands read.
enum Plan {
    Act(Vec<Planned>),
    /// It only looks: each line with what it asks to see.
    Look(Vec<(String, Wanted)>),
}

struct Planned {
    line: String,
    action: Action,
    /// The question of the `confirm` before it.
    confirm: Option<String>,
    /// The control it names by its number, and the frame the number was looked up on.
    numbered: Option<(Want, Basis)>,
}

#[derive(Deserialize)]
struct Arguments {
    commands: Vec<String>,
}

/// What the model says of its policy: one of these.
#[derive(Default, Deserialize)]
#[serde(default)]
struct OfPolicy {
    /// A whole policy.
    source: Option<String>,
    /// The functions of it that are written anew.
    patch: Option<String>,
    /// The revision it is to be again.
    back: Option<u64>,
    /// The number of one of earlier times.
    take: Option<u64>,
    /// Why it is over.
    stop: Option<String>,
}

impl OfPolicy {
    fn step(&self) -> Option<Policy> {
        let whole = self.source.clone().map(Policy::Whole);
        (whole.or(self.patch.clone().map(Policy::Patch)))
            .or(self.back.map(Policy::Back))
            .or(self.take.map(Policy::Take))
            .or(self.stop.clone().map(Policy::Stop))
    }
}

/// Why none of a call's commands runs.
struct Refusal {
    /// The command it is about: the one that does not read or names what is not there, else
    /// the call's first.
    line: Option<String>,
    /// For the model, after "Nothing ran: ".
    model: String,
    /// For the user, after the command: a few words.
    user: Wording,
}

impl Refusal {
    fn of(line: Option<&String>, model: impl Into<String>, user: Wording) -> Self {
        Self {
            line: line.cloned(),
            model: model.into(),
            user,
        }
    }
}

impl Session {
    // ---- the shell's words ----

    /// The shell's `live.start`. Each one is answered, in the end, by one `off` or `error`: the
    /// shell counts on that to tell what is said of a Live it has ended from what is said of
    /// the one the user turned on after it. It sends none while Live is on here.
    pub(super) fn live_start(&mut self, start: LiveStart) {
        // Whether it goes on from there or not, it is over.
        let left = self.config.talk.take().filter(|_| start.goes_on);
        self.looks_where_the_user_is();
        if !self.live_is_on()
            && let Some(why) = self.why_not(Switch::Live)
        {
            self.stands_as_before();
            return self.live_refuse_start(why);
        }
        if let Some(on) = self.live_mode.on.as_mut() {
            if !on.front {
                self.live_to_the_front(&start);
            }
            return;
        }
        if let Err(why) = self.live_begins(Some(&start), left) {
            self.live_refuse_start(why);
        }
    }

    /// Opens a session with the model, for the user who turned it on with `start` or for its work
    /// alone, and goes on with the talk that was `left`. An error is for the user.
    fn live_begins(
        &mut self,
        start: Option<&LiveStart>,
        left: Option<talk::Left>,
    ) -> Result<(), Wording> {
        let front = start.is_some();
        let by_client = start.is_some_and(|start| start.by_client);
        let text_only = start.is_none_or(|start| start.text_only);
        let no_agent = || say!("live.no_agent");
        let agent = self.live_mode.agent.ok_or_else(no_agent)?;
        if let Some(budget) = self.config.budget_usd.filter(|_| self.over_budget()) {
            return Err(budget_used_up(budget));
        }
        let same = |left: &talk::Left| left.model == self.agents[agent].config.model;
        let handle = (left.as_ref().filter(|left| same(left))).and_then(|left| left.handle.clone());
        let goes_on = handle.is_some();
        let mut talks = self.members.own_live().begins();
        let (link, heads) = self.live_open(&mut *talks, agent, handle, front, by_client)?;
        self.live_mode.starts += 1;
        let (n, inner) = (self.live_mode.starts, self.inner.clone());
        // The session's end is gone only when it is ending.
        let cx = Cx::new(move || drop(inner.send(Inner::LiveAsks(n))));
        let now = Instant::now();
        let config = self.agents[agent]
            .config
            .live
            .expect("the Live agent is the one with `live`");
        // One opened for its work goes on where the task's agents do.
        if front {
            self.working = Working::default();
        }
        self.live_mode.on = Some(On {
            n: self.live_mode.starts,
            front,
            work: self.members.work_of(agent).map(|_| work::Work::default()),
            wrote: None,
            claims: None,
            reply: None,
            owes: false,
            before: None,
            idle_off: Duration::from_secs_f64(config.idle_off_s),
            text_only,
            by_client,
            typed: Vec::new(),
            back: self.live_hands_over(&config),
            talk: left.map_or(Vec::new(), |left| left.lines),
            talks: Some(talks),
            cx,
            failed: None,
            heads,
            job: None,
            told: Onlooker::new(now),
            hold: None,
            link,
            handle: None,
            shown: LivePhase::Connecting,
            talk_of: None,
            activity: now,
            user_speaking: false,
            speaking: None,
            muted: None,
            queued: false,
            stopped: None,
            unanswered: false,
            unwritten: false,
            own: Own::default(),
            utterances: 0,
            heard: None,
            saying: None,
            aloud: None,
            calls: Vec::new(),
            next_call: 0,
            seen_calls: HashSet::new(),
            policy_call: None,
            policy_wakes: Vec::new(),
            policy_over: false,
            policy_known: false,
            silent_until: None,
            seen: None,
            seen_before: None,
            looked: None,
            frame_sent: None,
            list: list::List::default(),
            changed: self.world.frame.is_some(),
            input_tokens: 0,
            output_tokens: 0,
            cost_usd: None,
            began: now,
            mic_bytes: 0,
            voice_bytes: 0,
            frames: 0,
        });
        let (name, model) = (
            &self.agents[agent].config.name,
            self.agents[agent].model.name(),
        );
        let mut record = json!({"kind": "live", "event": "start", "agent": name, "model": model});
        if text_only {
            record["text_only"] = json!(true);
        }
        if !front {
            record["for_work"] = json!(true);
        }
        if goes_on {
            record["goes_on"] = json!(true);
        }
        self.record(record);
        if !self.live() {
            self.older_anew();
        }
        self.live_state(LivePhase::Connecting, None);
        Ok(())
    }

    /// Live does not start, for this reason.
    fn live_refuse_start(&mut self, reason: Wording) {
        self.live_state(LivePhase::Error, Some(reason));
    }

    pub(super) fn live_stop(&mut self) {
        self.live_off(LivePhase::Off, None);
    }

    /// Whether the user has Live on, whatever it is needed for besides.
    pub(super) fn live_is_on(&self) -> bool {
        self.live_mode.on.as_ref().is_some_and(|on| on.front)
    }

    pub(super) fn live_mic(&mut self, mic: LiveMic, samples: Bytes) {
        let Some(on) = self.live_mode.on.as_mut().filter(|on| !on.text_only) else {
            return;
        };
        if mic.rate != MIC_RATE || mic.channels != 1 {
            return self.live_off(
                LivePhase::Error,
                Some(say!(
                    "live.microphone_rate",
                    rate = mic.rate,
                    channels = u32::from(mic.channels),
                    takes = MIC_RATE,
                )),
            );
        }
        if on.link.ready {
            on.mic_bytes += samples.len() as u64;
            // A session that has ended says so itself (`LiveOut::Ended`).
            let _ = on.link.input.send(LiveIn::Audio(samples));
        }
    }

    pub(super) fn live_speech(&mut self, speaking: bool) {
        let rests = |on: &On| !on.text_only && on.calls.is_empty();
        if speaking && self.live_mode.on.as_ref().is_some_and(rests) {
            self.looks_where_the_user_is();
        }
        let Some(on) = self.live_mode.on.as_mut().filter(|on| !on.text_only) else {
            return;
        };
        on.user_speaking = speaking;
        on.activity = Instant::now();
        if speaking {
            on.silent_until = None;
            on.stopped = None;
            on.unanswered = true;
            on.unwritten = true;
            on.own = Own::default();
            on.muted = on.speaking;
            on.list.speech = true;
            on.aloud = None;
            self.live_drop("shell");
            self.live_happens(Happened::Speaks);
            self.talk_spoken_over();
        } else {
            // The provider did not cut the reply, or it would be over: its voice goes on.
            on.muted = None;
            self.live_happens(Happened::Silent);
        }
    }

    /// The user muted the microphone, or unmuted it. It is no activity: Live still turns itself off.
    pub(super) fn live_muted(&mut self, muted: bool) {
        let Some(on) = self.live_mode.on.as_mut() else {
            return;
        };
        // Unmuted, the audio that comes says so itself.
        if muted && on.link.ready {
            let _ = on.link.input.send(LiveIn::AudioEnd);
        }
        self.record(json!({"kind": "live", "event": "muted", "muted": muted}));
    }

    /// The shell holds the next action of the task under way back, while the model can do something
    /// about that; one that is held is let go on after `wait`.
    fn live_hold(&mut self, wait: Option<Duration>) {
        if let Some(wait) = wait {
            let hold = self.live_mode.on.as_mut().and_then(|on| on.hold.as_mut());
            if let Some(hold) = hold {
                hold.until = Some(Instant::now() + wait);
            }
            return;
        }
        // A policy acting on every frame is not held: what it does cannot wait for the words
        // (a game would be lost); the user's own keys and mouse still take that right from it.
        // Nor what it does for its own work: the provider takes back the calls the words are
        // spoken over, and its answer to them may be the next one.
        let under_way = self.live() && !self.policy_acts() && !self.live_acts();
        let Some(on) = self.live_mode.on.as_mut().filter(|on| on.back) else {
            return;
        };
        match on.hold.as_mut() {
            Some(hold) => hold.until = None,
            None if under_way => {
                on.hold = Some(Hold { until: None });
                self.send(CoreMessage::LiveHold(LiveHold { on: true }));
            }
            None => {}
        }
    }

    /// Whether the user speaks to Live, or did so just now and its model may still do something
    /// about the job.
    pub(super) fn live_heeds(&self) -> bool {
        self.live_mode.on.as_ref().is_some_and(|on| {
            let until = |hold: &Hold| hold.until.is_none_or(|until| Instant::now() < until);
            on.user_speaking || on.hold.as_ref().is_some_and(until)
        })
    }

    /// The task's next action goes on, when it was held back.
    fn live_let_go(&mut self) {
        if let Some(on) = self.live_mode.on.as_mut()
            && on.hold.take().is_some()
        {
            self.send(CoreMessage::LiveHold(LiveHold { on: false }));
        }
    }

    /// `live.heard`: what the shell's own speech engine wrote down of a short utterance. Nothing
    /// is heard while the microphone is out.
    pub(super) fn live_heard(&mut self, text: &str) {
        if self.live_mode.on.as_ref().is_some_and(|on| !on.text_only) {
            self.live_stop_word(text);
        }
    }

    /// The user's words, heard on this machine or typed for them: a stop word and nothing else
    /// stops the task under way at once, as the word typed into the app does; the model has the
    /// same words later and nothing left to stop.
    fn live_stop_word(&mut self, text: &str) {
        let Some(on) = &self.live_mode.on else { return };
        if !stops(text, &self.config.instant) {
            return;
        }
        // The local recognizer can report a word before the first audio reaches
        // Live. Do not silence the first request if there is nothing to revoke.
        if !self.live()
            && on.mic_bytes == 0
            && !on.unanswered
            && on.next_call == 0
            && self.right_is_unused()
            && !self.instants.busy()
        {
            return;
        }
        self.record(json!({"kind": "live", "event": "stop_word", "text": text}));
        self.stop_by_word();
    }

    /// A step of a task, while Live is on with the working agent.
    pub(super) fn live_step(&mut self, progress: Progress) {
        if self.live_knows(&progress.step) {
            return;
        }
        let Some(on) = self.live_mode.on.as_mut().filter(|on| on.back) else {
            return;
        };
        if matches!(progress.step, crate::progress::Step::Start { .. }) {
            on.own = Own::default();
        }
        let handed_over = on.job == Some(progress.task);
        if !handed_over {
            on.job = Some(progress.task);
            on.told.job_begins();
        }
        self.live_happens(Happened::Step {
            progress: Box::new(progress),
            handed_over,
        });
    }

    /// The model, which looks on, says `text` to the user.
    fn live_is_to_say(&mut self, text: String) {
        let note = Note {
            aloud: true,
            ..text.into()
        };
        self.tell(Whom::LooksOn, note);
    }

    /// Work was paused by `by`, as `text` tells the model. A user who took over knows that; of
    /// anything else it tells them.
    fn live_paused(&mut self, by: StoppedBy, text: String) {
        let note = Note {
            at_once: true,
            aloud: by != StoppedBy::Takeover,
            ..text.into()
        };
        self.tell(Whom::LooksOn, note);
    }

    /// Sends the model what it is to hear as the one that looks on, once that is due. Not while one side
    /// speaks. Returns when the next note is due, if one waits for its time.
    fn live_tell(&mut self, now: Instant) -> Option<Instant> {
        let on = self.live_mode.on.as_mut()?;
        let due = on.told.due(now)?;
        if !on.link.ready || on.user_speaking || on.speaking.is_some() {
            return None;
        }
        if now < due {
            return Some(due);
        }
        let (notes, says) = on.told.take(now);
        self.live_tells(notes, says);
        None
    }

    /// Sends notes, and what the model is to say.
    fn live_tells(&mut self, notes: Vec<String>, says: Vec<String>) {
        let on = self.live_mode.on.as_mut().expect("the caller saw it on");
        let [note, to_say] = match on.minds_its_work() {
            true => [work::HEAD, work::SAY],
            false => on.heads.each_ref().map(String::as_str),
        }
        .map(str::to_owned);
        let mut sent = Vec::new();
        if !notes.is_empty() {
            let text = format!("{note}\n{}", notes.join("\n"));
            let _ = on.link.input.send(LiveIn::Note(text.clone()));
            sent.push((false, text));
        }
        for say in says {
            let text = format!("{to_say}\n{say}");
            on.turn(text.clone());
            sent.push((true, text));
        }
        for (say, text) in sent {
            self.record(json!({"kind": "live", "event": "note", "say": say, "text": text}));
        }
    }

    /// Live's calls and its speech, when work is broken off.
    pub(super) fn live_break(&mut self, by: Break<'_>) {
        match by {
            Break::Words => self.live_abandon_calls(Some(
                "The user changed the task. Check what ran before continuing.",
            )),
            // An action of the front's may still wait for its grant, even when the user typed this
            // task while no agent held the desktop.
            Break::Begins => {
                self.live_abandon_calls(Some("The task changed. Check what ran before continuing."))
            }
            Break::Pause => self.live_waits(),
            Break::Stop { silent, .. } => self.live_stopped(silent),
            Break::Left => self.live_off(LivePhase::Off, None),
            Break::Heard { .. } => {}
            // It is the user's, not the task's: the work it has in one ends with the members'.
            Break::Halt | Break::Ends | Break::Ended | Break::Told => {}
        }
    }

    /// The task under way was paused: until the user speaks nothing the model calls runs, as after
    /// a stop, or it would let the task go on by itself.
    fn live_waits(&mut self) {
        let Some(on) = self.live_mode.on.as_mut() else {
            return;
        };
        for line in &mut on.talk {
            line.paused = false;
        }
        if on.stopped.is_none() {
            self.live_stopped(false);
        }
    }

    /// What the user and Live have said since the task was paused, oldest first; `None` when no
    /// words of the user's are among it.
    pub(super) fn live_heard_paused(&self) -> Option<String> {
        let lines = self
            .live_mode
            .on
            .as_ref()?
            .talk
            .iter()
            .filter(|line| line.paused);
        let users = |line: &Line| matches!(line.who, Speaker::User);
        lines.clone().any(users).then(|| {
            let line = |line: &Line| {
                let who = if users(line) { "User" } else { "Assistant" };
                format!("  {who}: {}", line.text.trim())
            };
            lines.map(line).collect::<Vec<_>>().join("\n")
        })
    }

    /// What the user said last since the task was paused, up to what Live said before it: words
    /// that came after a call are a line of their own.
    pub(super) fn live_said_last(&self) -> Option<String> {
        let talk = &self.live_mode.on.as_ref()?.talk;
        let users = |line: &&Line| matches!(line.who, Speaker::User);
        let paused = talk.iter().rev().take_while(|line| line.paused);
        let last = paused.skip_while(|line| !users(line)).take_while(users);
        let mut words: Vec<&str> = last.map(|line| line.text.trim()).collect();
        words.reverse();
        (!words.is_empty()).then(|| words.join(" "))
    }

    /// The number that all Live does while it talks goes by for the user: that of the first of it, which is
    /// `id` when nothing was done yet.
    pub(in crate::session) fn live_talk(&mut self, id: u64) -> Option<u64> {
        let on = self.live_mode.on.as_mut()?;
        Some(*on.talk_of.get_or_insert(id))
    }

    /// Something else is shown to the user now: what Live does after it is another thing.
    pub(in crate::session) fn live_talk_over(&mut self) {
        if let Some(on) = &mut self.live_mode.on {
            on.talk_of = None;
        }
    }

    /// Whether the words the user spoke last are still to come.
    pub(super) fn live_unwritten(&self) -> bool {
        self.live_mode.on.as_ref().is_some_and(|on| on.unwritten)
    }

    /// The user stopped the agents (the stop key, Escape twice, the word) or took the machine
    /// over: until they speak again nothing the model calls runs. A stop also silences it: the
    /// voice that is queued, and that of a reply that begins meanwhile, which answers what was
    /// said before the stop.
    fn live_stopped(&mut self, silence: bool) {
        let Some(on) = self.live_mode.on.as_mut() else {
            return;
        };
        on.stopped = Some(Stop {
            at: Instant::now(),
            silent: silence || on.stopped.as_ref().is_some_and(|stop| stop.silent),
            owed: on.unanswered,
        });
        on.policy_wakes.clear();
        self.record(json!({"kind": "live", "event": "stopped", "silenced": silence}));
        self.live_unsent("the user stopped you or took over.", |state| {
            matches!(
                state,
                CallState::Told
                    | CallState::Waiting { .. }
                    | CallState::Consulting
                    | CallState::Parked
                    | CallState::Judging
                    | CallState::Locating(_)
            )
        });
        if silence {
            let on = self.live_mode.on.as_mut().expect("seen above");
            on.muted = on.speaking;
            self.live_drop("stop");
        }
    }

    /// The calls in one of `these` states send nothing more, because of `why`. Sent calls still
    /// get the receipt (including partial input) from the gate; unsent ones must never get to use
    /// a later grant.
    fn live_unsent(&mut self, why: &str, these: fn(&CallState) -> bool) {
        let calls = self.live_mode.on.iter_mut();
        let calls = calls.flat_map(|on| on.calls.extract_if(.., |call| these(&call.state)));
        for call in calls.collect::<Vec<_>>() {
            self.live_take_back(&call);
            self.live_ends_here(call, why);
        }
    }

    /// The user pressed a key or a button, or scrolled, while no agent held the right to act:
    /// the gate has no take-over to tell of then, and for Live it is one all the same. What the
    /// model calls until they speak again, it decided before they did something themselves.
    pub(super) fn live_input(&mut self) {
        if self.is_reached_for() {
            return self.takes_over(self.has_let_go());
        }
        let stop = Break::Stop {
            silent: false,
            gate: None,
        };
        if self.watching() {
            let broke = self.break_off(stop);
            return self.takes_over(broke.looks_let_go);
        }
        let Some(on) = self.live_mode.on.as_mut() else {
            return;
        };
        let unanswered = on.unanswered;
        match on.stopped.as_mut() {
            // It holds already: words that lift it are said after this input too.
            Some(stop) => {
                stop.at = Instant::now();
                stop.owed |= unanswered;
            }
            None => {
                let broke = self.break_off(stop);
                self.takes_over(broke.looks_let_go);
            }
        }
    }

    /// The shell sent a frame.
    pub(super) fn live_frame(&mut self, changed: &Changed) {
        if let Some(on) = self.live_mode.on.as_mut()
            && !matches!(changed, Changed::Nothing {})
        {
            on.changed = true;
        }
    }

    /// The shell would not give the Live agent the right to act, for this call or for its policy.
    pub(super) fn live_refused(&mut self, call: Option<&str>, reason: RefusedReason) {
        let Some(on) = self.live_mode.on.as_mut() else {
            return;
        };
        let (why, user) = match reason {
            RefusedReason::UserActive => (
                "the user is using the mouse or the keyboard right now. Say so, and try again \
                 when they ask.",
                say!("live.user_active"),
            ),
            RefusedReason::Stopped => (
                "the user pressed stop. They press the start key before you can act again.",
                say!("live.start_first"),
            ),
        };
        let refused: Vec<Pending> = on
            .calls
            .extract_if(.., |one| {
                Some(&*one.reply_id) == call && matches!(&one.state, CallState::Waiting { .. })
            })
            .collect();
        for call in refused {
            if let CallState::Waiting { going, .. } = &call.state
                && let Some(first) = going.front()
            {
                self.live_told(
                    first.line().to_string(),
                    ReceiptStatus::Rejected,
                    None,
                    Some(user.clone()),
                );
            }
            self.live_ends_here(call, why);
        }
        // Its policy cannot act without the right either.
        self.own_policy_ends(&say!("why.right_refused", why = why));
    }

    // ---- the model's session ----

    /// Opens a session of the agent's model, new or from a handle, as the team's own Live has it
    /// begin, and reads its events. Returns what stands above what the model is told, too.
    fn live_open(
        &mut self,
        talks: &mut dyn Talks,
        agent: usize,
        resume: Option<String>,
        front: bool,
        by_client: bool,
    ) -> Result<(Link, [String; 2]), Wording> {
        let writing = self.config.policy.is_some();
        let writing = writing.then(|| self.policy_writing(agent, false));
        let agent = &self.agents[agent];
        let config = agent.config.live.as_ref().expect("a Live agent has it");
        let back = self.live_hands_over(config);
        let mut here = prompt::live_here(
            &agent.config,
            agent.points,
            back,
            &self.config,
            self.platform,
        );
        here.commands.push_str(&self.looks_told());
        here.looks = self.look_words();
        let opening = talks.opens(&here);
        let direct = opening.tools.iter().any(|tool| tool.name == ACT);
        let mut setup = LiveSetup {
            instructions: self.config.told(opening.instructions),
            tools: opening.tools,
            resume,
        };
        if let Some(extra) = &agent.config.instruction {
            setup.instructions += "\n\n";
            setup.instructions += extra;
        }
        let writing = writing.filter(|_| setup.tools.iter().any(|tool| tool.name == POLICY));
        if let Some(writing) = writing {
            setup.instructions += &format!("\nHow a policy is written:\n{writing}\n");
        }
        if let Some(tools) = self
            .config
            .checks
            .as_ref()
            .and_then(|t| t.tools.get(&agent.config.name))
        {
            for tool in tools.keys() {
                let mut parameters = json!({"type":"OBJECT","properties":{"question":{"type":"STRING"}},"required":["question"]});
                if tool == "select" {
                    parameters["properties"]["candidates"] =
                        json!({"type":"ARRAY","items":{"type":"STRING"}});
                    parameters["required"] = json!(["question", "candidates"]);
                }
                let description = match tool.as_str() {
                    "find" => "Find a unique visible control by description. Returns image pixels.",
                    "check" => "Ask a quick yes/no question about the current screen.",
                    "select" => "Pick one of the supplied candidate IDs from the current screen.",
                    _ => "Check the visible result of an operation.",
                };
                setup
                    .instructions
                    .push_str(&format!("\n{tool} is read-only. {description}"));
                setup.tools.push(LiveTool {
                    name: tool.clone(),
                    description: description.into(),
                    parameters,
                    blocking: true,
                });
            }
        }
        self.live_can_be_given_work(&mut setup, direct);
        let above = setup.instructions.len();
        let memories = self.memory_goes_to_live(&mut setup, front, by_client);
        let memory = above..setup.instructions.len();
        if let Some(told) = self.displays_told() {
            setup.instructions += &format!("\n{told}");
        }
        let resumed = setup.resume.is_some();
        // The records have what is remembered of the user by its numbers, as for a task.
        let mut instructions = setup.instructions.clone();
        instructions.replace_range(memory, "");
        let tools: Vec<Value> = (setup.tools.iter())
            .map(|tool| {
                json!({
                    "name": tool.name, "description": tool.description, "parameters": tool.parameters,
                })
            })
            .collect();
        let LiveSession { input, mut events } =
            agent.model.live(setup).map_err(|error| ended(&error))?;
        let mut opens =
            json!({"kind": "live", "event": "opens", "resumed": resumed, "memories": memories});
        let told = json!({"instructions": instructions, "tools": tools});
        // One that is opened to go on is told the same again.
        if self.live_mode.told != told {
            opens["told"] = told.clone();
            self.live_mode.told = told;
        }
        self.record(opens);
        self.live_mode.links += 1;
        let id = self.live_mode.links;
        let inner = self.inner.clone();
        let reader = tokio::spawn(async move {
            while let Some(event) = events.recv().await {
                if inner.send(Inner::Live { link: id, event }).is_err() {
                    return;
                }
            }
        })
        .abort_handle();
        let link = Link {
            id,
            input,
            reader,
            ready: false,
            opened: Instant::now(),
            resumed,
            frames: 0,
        };
        Ok((link, [opening.note, opening.say]))
    }

    /// Goes on in a new session from the newest handle: the provider is about to close this
    /// one, or it broke. What the old one had under way is given up.
    fn live_reopen(&mut self) -> Result<(), Wording> {
        let agent = self.live_mode.agent.expect("Live is on");
        let on = self.live_mode.on.as_mut().expect("Live is on");
        let (handle, front, by_client) = (on.handle.clone(), on.front, on.by_client);
        let mut talks = on.talks.take().expect("it is told nothing now");
        let opened = self.live_open(&mut *talks, agent, handle, front, by_client);
        let on = self.live_mode.on.as_mut().expect("Live is on");
        on.talks = Some(talks);
        let (link, heads) = opened?;
        on.heads = heads;
        self.live_abandon_calls(None);
        // The old session's voice came ahead of its playing: what is queued of it is not said.
        self.live_drop("session");
        let on = self.live_mode.on.as_mut().expect("Live is on");
        on.link.reader.abort();
        on.link = link;
        on.speaking = None;
        on.muted = None;
        on.saying = None;
        on.aloud = None;
        on.heard = None;
        // The new session is shown the screen at once.
        on.seen = None;
        on.seen_before = None;
        on.looked = None;
        on.frame_sent = None;
        on.list = list::List::default();
        on.changed = self.world.frame.is_some();
        on.reply = None;
        on.owes = false;
        on.before = None;
        if let Some(work) = on.work.as_mut() {
            *work = work::Work::default();
        }
        Ok(())
    }

    pub(super) fn live_event(&mut self, link: u64, event: LiveOut) {
        let Some(on) = self.live_mode.on.as_mut().filter(|on| on.link.id == link) else {
            return;
        };
        let now = Instant::now();
        on.minds(&event, now);
        match event {
            LiveOut::Ready => on.link.ready = true,
            LiveOut::Audio { reply, rate, pcm } => {
                on.activity = now;
                if on.speaking != Some(reply) && on.silent_until.is_some_and(|until| now < until) {
                    on.muted = Some(reply);
                }
                on.speaking = Some(reply);
                on.unanswered = false;
                if on.stopped.as_ref().is_some_and(|stop| stop.silent) {
                    on.muted = Some(reply);
                }
                if on.front && on.muted != Some(reply) {
                    on.queued = true;
                    on.voice_bytes += pcm.len() as u64;
                    let audio = LiveAudio { rate, channels: 1 };
                    // Not recorded: no audio is kept, and a line for each piece says nothing.
                    let _ = self.out.send(crate::ToShell {
                        message: CoreMessage::LiveAudio(audio),
                        block: pcm,
                    });
                }
            }
            LiveOut::Heard(text) => {
                on.activity = now;
                on.unanswered = true;
                on.aloud = None;
                if on
                    .stopped
                    .as_ref()
                    .is_some_and(|stop| !stop.owed && now - stop.at > HEARD_AFTER_STOP)
                {
                    on.stopped = None;
                }
                let id = match &on.heard {
                    Some(id) => id.clone(),
                    None => {
                        on.utterances += 1;
                        let id = format!("live-{}-w{}", on.n, on.utterances);
                        on.heard = Some(id.clone());
                        // Words the shell did not hear, too low for it, are new ones all the same.
                        if !on.unwritten {
                            on.own = Own::default();
                        }
                        id
                    }
                };
                on.unwritten = false;
                self.live_moved_on();
                self.live_words(Speaker::User, id, text.clone(), false);
                self.live_is_answered();
                self.live_happens(Happened::Heard(text));
            }
            LiveOut::Said { reply, text } => {
                on.activity = now;
                if on.speaking != Some(reply) && on.silent_until.is_some_and(|until| now < until) {
                    on.muted = Some(reply);
                }
                if on.muted == Some(reply) {
                    return;
                }
                on.speaking = Some(reply);
                on.unanswered = false;
                // What the user says next is a new utterance.
                on.heard = None;
                let id = match &on.saying {
                    Some((saying, id)) if *saying == reply => id.clone(),
                    _ => {
                        on.utterances += 1;
                        let id = format!("live-{}-w{}", on.n, on.utterances);
                        on.saying = Some((reply, id.clone()));
                        on.aloud = Some(String::new());
                        id
                    }
                };
                if let Some(aloud) = &mut on.aloud {
                    aloud.push_str(&text);
                }
                self.live_words(Speaker::Agent, id, text, false);
            }
            LiveOut::ToolCall {
                reply,
                call,
                name,
                arguments,
            } => {
                if !on.seen_calls.insert(call.clone()) {
                    let output = "This call was already received. Nothing was repeated. Check the current state.";
                    let _ = on.link.input.send(LiveIn::ToolResult {
                        call: call.clone(),
                        name,
                        output: output.into(),
                    });
                    self.record(json!({
                        "kind": "live", "event": "result", "call": call, "output": output,
                    }));
                    return;
                }
                on.activity = now;
                on.heard = None;
                on.unanswered = false;
                self.live_called((reply, call), name, arguments, now);
            }
            LiveOut::Looked { frames, .. } => {
                let newest = on.link.frames == frames;
                let before = on.seen_before.as_ref().filter(|_| !newest);
                on.looked = before.or(on.seen.as_ref()).map(|basis| Looked {
                    at: now,
                    basis: basis.clone(),
                    newest,
                });
            }
            LiveOut::Cancelled(ids) => {
                on.seen_calls.extend(ids.iter().cloned());
                let taken: Vec<Pending> = on
                    .calls
                    .extract_if(.., |call| ids.contains(&call.call))
                    .collect();
                self.record(json!({"kind": "live", "event": "cancelled", "calls": ids}));
                // A cancelled change must not go in later, even after a new grant.
                let on = self.live_mode.on.as_mut().expect("seen above");
                if on
                    .policy_call
                    .as_ref()
                    .is_some_and(|(call, ..)| ids.contains(&call.call))
                {
                    on.policy_call = None;
                    self.own_policy_ends(&say!("why.change_cancelled"));
                }
                for call in taken {
                    self.live_take_back(&call);
                }
            }
            LiveOut::Interrupted => {
                on.muted = on.speaking;
                self.live_drop("server");
            }
            LiveOut::ReplyEnded { reply, cut } => {
                // A reply the user spoke over was under way before: it is not the answer.
                if let Some(stop) = on.stopped.as_mut()
                    && !cut
                {
                    stop.owed = false;
                }
                if on.speaking == Some(reply) {
                    on.speaking = None;
                }
                if on.muted == Some(reply) {
                    on.muted = None;
                }
                if let Some(aloud) = on.aloud.take().filter(|_| !cut) {
                    self.live_said_at_work(&aloud);
                    self.live_happens(Happened::Said(aloud));
                }
            }
            LiveOut::Usage(usage) => {
                on.input_tokens += usage.input_tokens;
                on.output_tokens += usage.output_tokens;
                if let Some(cost) = usage.cost_usd {
                    on.cost_usd = Some(on.cost_usd.unwrap_or(0.0) + cost);
                    self.costs(cost);
                }
                let on = self.live_mode.on.as_ref().expect("seen above");
                let totals = LiveUsage {
                    input_tokens: on.input_tokens,
                    output_tokens: on.output_tokens,
                    cost_usd: on.cost_usd,
                };
                self.record(json!({
                    "kind": "live",
                    "event": "usage",
                    "turn_input_tokens": usage.input_tokens,
                    "turn_output_tokens": usage.output_tokens,
                    "turn_cost_usd": usage.cost_usd,
                    "input_tokens": totals.input_tokens,
                    "output_tokens": totals.output_tokens,
                    "cost_usd": totals.cost_usd,
                }));
                if on.front {
                    let _ = self.out.send(crate::ToShell {
                        message: CoreMessage::LiveUsage(totals),
                        block: Bytes::new(),
                    });
                }
                if let Some(cost) = usage.cost_usd {
                    self.live_work_spent(cost);
                    let task = self.task.as_ref();
                    if let Some(task) = task.filter(|task| task.state != TaskState::Ended) {
                        self.has_cost(task.id, cost);
                    }
                }
                self.mind_the_budget();
            }
            LiveOut::Resumable(handle) => on.handle = Some(handle),
            LiveOut::GoAway { .. } => {
                if on.handle.is_some()
                    && !on.link.just_reopened(now)
                    && let Err(why) = self.live_reopen()
                {
                    self.live_breaks(why);
                }
            }
            LiveOut::Ended(error) => {
                let why = match &error {
                    Some(error) => ended(error),
                    None => say!("live.session_ended"),
                };
                // Without money on the account a new session would go the same way, at the next word.
                let no_money = (error.as_ref())
                    .is_some_and(|error| error.trouble(false) == ra_model::Trouble::Quota);
                // One that was up and left a handle goes on in a new session; one that never
                // came up would fail the same way again, and so would one that ends as soon as
                // it was opened again. The talk of an earlier session that cannot be had any more
                // is no reason not to begin a new one.
                let too_late = on.link.resumed && !on.link.ready && on.handle.is_none();
                let again = too_late
                    || on.link.ready
                        && on.handle.is_some()
                        && !on.link.just_reopened(now)
                        && !no_money;
                self.record(
                    json!({"kind": "live", "event": "ended", "reason": why, "again": again}),
                );
                let failed = match again {
                    true => self.live_reopen().err(),
                    false => Some(why),
                };
                if let Some(why) = failed {
                    self.live_breaks(why);
                }
            }
        }
    }

    // ---- the team's own Live ----

    /// It is told what happened, and what it asks for is done.
    fn live_happens(&mut self, what: Happened) {
        let now = self.live_now();
        let Some(on) = self.live_mode.on.as_mut().filter(|on| on.failed.is_none()) else {
            return;
        };
        let mut talks = on
            .talks
            .take()
            .expect("it returns before anything else happens");
        talks.happens(what, &on.cx.at(now));
        on.talks = Some(talks);
        self.live_asks();
    }

    fn live_now(&self) -> Now {
        let (Some(on), Some(agent)) = (&self.live_mode.on, self.live_mode.agent) else {
            return Now::default();
        };
        let agent = &self.agents[agent];
        let open = !on.calls.is_empty() || on.policy_call.is_some();
        Now {
            acted: on.own.acted,
            in_vain: on.own.in_vain,
            free: !on.user_speaking
                && !open
                && on.stopped.is_none()
                && !self.live()
                && !self.screen_hidden()
                && !self.config.read_only()
                && agent.config.may_act,
            space: on.seen.as_ref().map(|seen| Space {
                points: agent.points,
                image: seen.geometry.image,
                from: [0.0; 2],
            }),
        }
    }

    /// Does what the team's own Live asked for, in that order.
    pub(super) fn live_asks(&mut self) {
        let next = |on: &On| on.failed.is_none().then(|| on.cx.next()).flatten();
        while let Some(asked) = self.live_mode.on.as_ref().and_then(next) {
            self.live_does(asked);
        }
    }

    /// Whether what comes from this Live is of the one that is on.
    pub(super) fn live_is_the(&self, n: u64) -> bool {
        self.live_mode.on.as_ref().is_some_and(|on| on.n == n)
    }

    fn live_does(&mut self, asked: Do) {
        match asked {
            Do::Turn(text) => {
                let on = self.live_mode.on.as_mut().expect("it asked");
                on.turn(text.clone());
                self.record(json!({"kind": "live", "event": "note", "say": true, "text": text}));
            }
            Do::Note { text, at_once } => {
                let note = Note {
                    at_once,
                    ..text.into()
                };
                self.tell(Whom::LooksOn, note);
            }
            Do::Say(text) => self.live_is_to_say(text),
            Do::Wake { text, over } => {
                let on = self.live_mode.on.as_mut().expect("it asked");
                on.policy_wakes.push(text);
                on.policy_over |= over && on.stopped.is_none();
                self.live_policy_wakes();
            }
            Do::Hold(wait) => self.live_hold(wait),
            Do::LetGo => self.live_let_go(),
            // Whoever told it of something counts on Live being on: it goes off with the next input.
            Do::Fail(why) => {
                let on = self.live_mode.on.as_mut().expect("it asked");
                on.failed.get_or_insert(why.into());
                let _ = self.inner.send(Inner::LiveAsks(on.n));
            }
            Do::Run(Called {
                id,
                name,
                arguments,
            }) => {
                if let Some(call) = self.live_open_call(&id) {
                    self.live_call(call, &name, &arguments);
                }
            }
            Do::Answer { call, text } => {
                if let Some(call) = self.live_open_call(&call) {
                    self.live_answer(&call, text);
                }
            }
            Do::Act { call, commands } => {
                let arguments = json!({ "commands": commands }).to_string();
                if let Some(call) = self.live_open_call(&call) {
                    self.live_call(call, ACT, &arguments);
                }
            }
            Do::HandOver { call, job } => {
                let arguments = json!({ "job": job }).to_string();
                if let Some(call) = self.live_open_call(&call) {
                    self.live_call(call, HAND_OVER, &arguments);
                }
            }
            Do::StopJob { call } => {
                let arguments = json!({ "stop": true }).to_string();
                if let Some(call) = self.live_open_call(&call) {
                    self.live_call(call, HAND_OVER, &arguments);
                }
            }
            Do::Policy { call, policy } => {
                let arguments = match policy {
                    Policy::Whole(source) => json!({ "source": source }),
                    Policy::Patch(source) => json!({ "patch": source }),
                    Policy::Back(number) => json!({ "back": number }),
                    Policy::Take(number) => json!({ "take": number }),
                    Policy::Stop(why) => json!({ "stop": why }),
                    Policy::GoOn => json!({}),
                };
                if let Some(call) = self.live_open_call(&call) {
                    self.live_call(call, POLICY, &arguments.to_string());
                }
            }
        }
    }

    /// The call of this id, when nothing was done about it yet.
    fn live_open_call(&mut self, id: &str) -> Option<Pending> {
        let calls = &mut self.live_mode.on.as_mut()?.calls;
        let is = |call: &Pending| call.reply_id == id && matches!(call.state, CallState::Told);
        let at = calls.iter().position(is)?;
        Some(calls.remove(at))
    }

    // ---- actions ----

    /// The model called a tool: the team's own Live says what comes of it.
    fn live_called(
        &mut self,
        (reply, call): (u64, String),
        name: String,
        arguments: String,
        arrived: Instant,
    ) {
        let for_work = self.live_acts();
        let on = self.live_mode.on.as_mut().expect("its session's event");
        on.next_call += 1;
        let pending = Pending {
            call,
            for_work,
            acts: name == ACT,
            name: name.clone(),
            reply_id: format!("live-{}-c{}", on.n, on.next_call),
            arrived,
            state: CallState::Told,
            unsent: Vec::new(),
        };
        if on
            .before
            .as_ref()
            .is_some_and(|before| before.has(reply, arrived))
        {
            return self.live_answer(&pending, work::TOO_EARLY.into());
        }
        let id = pending.reply_id.clone();
        on.calls.push(pending);
        self.live_happens(Happened::Called(Called {
            id,
            name,
            arguments,
        }));
    }

    /// A call is done as one of the app's tool `tool`: its commands are read, all of them before any
    /// runs.
    fn live_call(&mut self, mut pending: Pending, tool: &str, arguments: &str) {
        let (for_work, arrived) = (pending.for_work, pending.arrived);
        let on = self.live_mode.on.as_ref().expect("its call is open");
        let has_memory = self.live_has_memory(on.front, on.by_client);
        let on = self.live_mode.on.as_mut().expect("its call is open");
        if tool == work::TOOL && self.members.live().is_some() {
            return self.live_says_how_it_stands(pending, arguments);
        }
        if tool == memory::TOOL && has_memory {
            let answer = self.memory_of_live(arguments);
            return self.live_answer(&pending, answer);
        }
        if on.back && tool == HAND_OVER {
            return self.live_delegate(pending, arguments);
        }
        let front = self.live_mode.agent.expect("Live is on");
        if self
            .tools_for(front)
            .is_some_and(|tools| tools.contains_key(tool))
        {
            if self
                .live_mode
                .on
                .as_ref()
                .is_some_and(|on| on.stopped.is_some())
            {
                return self.live_answer(&pending, "Query cancelled after stop.".into());
            }
            if let Err(e) = self.ask_tool(front, &pending.reply_id, tool, arguments) {
                return self.live_answer(&pending, e);
            }
            pending.state = CallState::Consulting;
            self.live_mode.on.as_mut().unwrap().calls.push(pending);
            return;
        }
        if self.config.read_only()
            || !self.agents[front].config.may_act
            || (tool != ACT && !(tool == POLICY && self.config.policy.is_some()))
        {
            return self.live_answer(
                &pending,
                "Nothing ran: that tool is not allowed in this session.".into(),
            );
        }
        if tool == POLICY {
            return self.live_policy(pending, arguments);
        }
        pending.acts = true;
        let commands = serde_json::from_str::<Arguments>(arguments)
            .map(|arguments| arguments.commands)
            .unwrap_or_default();
        self.may_have_passwords(&commands.join("\n"));
        self.record(json!({
            "kind": "live",
            "event": "call",
            "call": pending.call,
            "reply_id": pending.reply_id,
            "commands": commands,
        }));
        if let [line] = commands.as_slice()
            && looks(line)
            && self.live_observation() != Observation::A11yTree
        {
            return self.live_recent(pending);
        }
        if self.live_is_to_wait() {
            if let Some(why) = self.live_is_paused() {
                return self.live_answer(&pending, why.into());
            }
            pending.state = CallState::Parked;
            let on = self.live_mode.on.as_mut().expect("seen above");
            on.calls.push(pending);
            return;
        }
        if self.own_policy() == Some(front) {
            // It acts itself: that ends its policy, as it was told, and it hears nothing of it.
            let on = self.live_mode.on.as_mut().expect("seen above");
            on.policy_known = true;
            self.own_policy_ends(&say!("why.live_acts"));
            let on = self.live_mode.on.as_mut().expect("seen above");
            on.policy_known = false;
        }
        let commands = match for_work {
            true => self.live_keeps_the_list(&mut pending, commands),
            false => commands,
        };
        if commands.is_empty() && !pending.unsent.is_empty() {
            let output = pending.unsent.join("\n");
            return self.live_answer(&pending, output);
        }
        match self.live_plan(&commands, arrived) {
            Ok((basis, Plan::Act(planned))) => self.live_goes(pending, basis, planned),
            // A look needs no right to act: the shell is asked at once.
            Ok((basis, Plan::Look(lines))) => {
                let agent = self.live_mode.agent.expect("Live is on");
                let on = (basis.geometry, self.agents[agent].points);
                let of = For::Live(pending.reply_id.clone());
                let asked = (lines.into_iter().zip(1..))
                    .map(|((line, wanted), n)| {
                        let asked = self.look(agent, of.clone(), (n, &line), wanted, on);
                        (line, asked)
                    })
                    .collect();
                pending.state = CallState::Looking(asked);
                let on = self.live_mode.on.as_mut().expect("seen above");
                on.calls.push(pending);
            }
            Err(refusal) => {
                pending.state = CallState::Sent(Vec::new());
                self.live_refuse(&pending, refusal);
            }
        }
    }

    /// What the model is shown of the screen.
    fn live_observation(&self) -> Observation {
        let agent = self.live_mode.agent.expect("Live is on");
        self.agents[agent].config.observation.unwrap_or_default()
    }

    /// None of the call's commands runs: the user sees which and why, the model is answered.
    fn live_refuse(&mut self, pending: &Pending, refusal: Refusal) {
        if let Some(line) = refusal.line.filter(|_| !pending.for_work) {
            self.live_told(line, ReceiptStatus::Rejected, None, Some(refusal.user));
        }
        let mut output = format!("Nothing ran: {}", refusal.model);
        for line in &pending.unsent {
            output.push_str(&format!("\n{line}"));
        }
        self.live_answer(pending, output);
        if pending.for_work {
            self.live_came_to_nothing("took no action");
        }
    }

    /// The model called `act` with `recent` alone: the key frames of the last seconds go to it as
    /// one picture it does not answer, with the call's result. It is a look, and
    /// waits for nobody: not for the right to act, nor for the working agent's job to end.
    fn live_recent(&mut self, call: Pending) {
        let agent = self.live_mode.agent.expect("Live is on");
        let name = self.agents[agent].config.name.clone();
        let output = match self.recent_sheet(&name, None) {
            Ok(sheet) => {
                self.live_shows(sheet.text, sheet.jpeg);
                "`recent` -> done: they are in the picture with this result".to_string()
            }
            Err(why) => format!("`recent` -> {why}"),
        };
        self.live_answer(&call, output);
    }

    /// The model handed something to the working agent: a job, which starts a task of the
    /// session's turn-based agents with the end of the conversation beside it; words for the
    /// task under way, which go to it as the user's own do; or a stop. The call gets its response
    /// at once; that for words to a paused task, once its model has read them.
    fn live_delegate(&mut self, mut call: Pending, arguments: &str) {
        let handed = serde_json::from_str::<Handed>(arguments).unwrap_or_default();
        let job = handed
            .job
            .as_deref()
            .map(str::trim)
            .filter(|job| !job.is_empty());
        self.record(json!({
            "kind": "live",
            "event": "delegate",
            "call": call.call,
            "job": job,
            "stop": handed.stop,
        }));
        if self.live_works() {
            let output = self.live_gives_work(job, handed.stop);
            return self.live_answer(&call, output);
        }
        let on = self.live_mode.on.as_mut().expect("its session's event");
        if let Some(job) = job
            && !handed.stop
            && on.stopped.is_none()
            && self.paused()
        {
            let owner = call.reply_id.clone();
            call.state = CallState::Judging;
            let on = self.live_mode.on.as_mut().expect("seen above");
            on.calls.push(call);
            self.live_let_go();
            return self.said_to_paused(job.to_string(), Some(owner));
        }
        let mut output = self.live_hand_over(job, handed.stop);
        // The team's Live handed it over in the place of something the model would have done itself.
        if call.name == ACT {
            output = format!(
                "Nothing of this call ran: you were not getting to the end of it yourself, so the app \
                 handed it over. {output}"
            );
        }
        self.live_answer(&call, output);
    }

    fn live_hand_over(&mut self, job: Option<&str>, stop: bool) -> String {
        let under_way = self.live();
        if stop {
            if !under_way {
                return "No job is under way.".into();
            }
            // As the word stop does, but the model goes on speaking: it tells the user.
            self.take_back();
            self.stop_task(StoppedBy::User);
            // Let go before that, the action held back would run.
            self.live_let_go();
            return "The working agent's job is stopped. Tell the user in a few words.".into();
        }
        let Some(job) = job else {
            return "Nothing done: give `job`, or `stop` as true.".into();
        };
        let on = self.live_mode.on.as_ref().expect("its session's event");
        if on.stopped.is_some() {
            return "Nothing done: the user stopped you or took the mouse and the keyboard \
                    after you decided this. Nothing is handed over until they ask again."
                .into();
        }
        if under_way {
            self.on_user_text(job.to_string(), None);
            self.live_let_go();
            return "Passed on to the working agent.".into();
        }
        let talk = talk_for_the_job(&on.talk, &on.own.lines);
        match self.start_task(job.to_string()) {
            Taken::Started(task) => {
                let front = self.live_mode.agent.expect("Live is on");
                let from = self.agents[front].config.name.clone();
                if let Some(talk) = talk {
                    for i in 0..self.agents.len() {
                        let config = &self.agents[i].config;
                        if config.may_act && config.live.is_none() {
                            let note = Note {
                                from: Some(from.clone()),
                                ..talk.as_str().into()
                            };
                            self.tell(Whom::Agent(i), note);
                        }
                    }
                }
                (self.task.as_mut().expect("it began")).by_live = true;
                let on = self.live_mode.on.as_mut().expect("seen above");
                on.job = Some(task);
                on.told.job_begins();
                "The working agent has begun. Its steps come to you as notes: do not read \
                 them aloud. Tell the user in a few words that it is being done."
                    .into()
            }
            Taken::Refused(why) => format!("Nothing started: {why}"),
            Taken::UnderWay(_) | Taken::Instant => {
                unreachable!("no task was under way, and a job is not matched as a command")
            }
        }
    }

    /// The model says what becomes of its policy. The call is answered once that is known
    /// ([`Session::live_policy_answer`]).
    fn live_policy(&mut self, call: Pending, arguments: &str) {
        let asked = serde_json::from_str::<OfPolicy>(arguments).unwrap_or_default();
        self.record(json!({
            "kind": "live",
            "event": "policy",
            "call": call.call,
            "source": asked.source,
            "patch": asked.patch,
            "back": asked.back,
            "take": asked.take,
            "stop": asked.stop,
        }));
        let agent = self.live_mode.agent.expect("Live is on");
        let on = self.live_mode.on.as_ref().expect("its session's event");
        let why_not = if on.stopped.is_some() {
            Some("the user stopped you or took over after you decided this")
        } else if self.live_has_work() {
            Some("you have no policy while you have work: do it with `act`")
        } else if self.live() {
            Some("the right to act is the working agent's")
        } else if on.policy_call.is_some() {
            Some("your last change is still being tried: wait for its answer")
        } else {
            None
        };
        if let Some(why) = why_not {
            return self.live_answer(&call, format!("refused: {why}"));
        }
        let Some(policy) = asked.step() else {
            let why = "refused: give one of `source`, `patch`, `back`, `take` and `stop`";
            return self.live_answer(&call, why.into());
        };
        let done = match &policy {
            Policy::Whole(_) | Policy::Take(_) => "it runs, and you are told what it says",
            Policy::Patch(_) | Policy::Back(_) => "changed: it runs on",
            Policy::GoOn | Policy::Stop(_) => STOPPED,
        };
        let on = self.live_mode.on.as_mut().expect("seen above");
        on.policy_call = Some((call, done));
        if let Some(result) = self.policy_given(agent, policy) {
            self.live_policy_answer(result);
        }
    }

    /// What became of what the model asked of its policy: the answer to its call.
    pub(super) fn live_policy_answer(&mut self, result: Result<(), String>) {
        let version = self.policy_version();
        let Some(on) = self.live_mode.on.as_mut() else {
            return;
        };
        let Some((call, done)) = on.policy_call.take() else {
            return;
        };
        let output = match result {
            // It may tell the user.
            Ok(()) if done == STOPPED => return self.live_answer(&call, done.into()),
            Ok(()) => format!("{done}. This is version {version}."),
            Err(why) => format!("not done: {why}"),
        };
        on.silent_until = Some(Instant::now() + POLICY_SILENCE);
        self.live_answer(&call, output);
    }

    /// Something of its policy for the model: a turn it may answer with its tool, and with words
    /// for the user once it is `over`. What it ends itself it hears of with the answer to its call.
    pub(super) fn live_policy_told(&mut self, text: String, over: bool) {
        let on = self.live_mode.on.as_ref();
        if on.is_none_or(|on| on.policy_call.is_some() || on.policy_known) {
            return;
        }
        self.live_happens(Happened::Policy { text, over });
    }

    /// Sends the policy's wakes that wait, once the session is ready.
    fn live_policy_wakes(&mut self) {
        let Some(on) = self
            .live_mode
            .on
            .as_mut()
            .filter(|on| on.link.ready && !on.policy_wakes.is_empty())
        else {
            return;
        };
        on.activity = Instant::now();
        let over = std::mem::take(&mut on.policy_over);
        on.silent_until = (!over).then(|| Instant::now() + POLICY_SILENCE);
        let wakes = std::mem::take(&mut on.policy_wakes);
        for text in &wakes {
            on.turn(text.clone());
        }
        for text in wakes {
            self.record(json!({"kind": "live", "event": "policy_wake", "text": text}));
        }
    }

    // ---- words typed for the user ----

    /// `text` from `client` ([`crate::Outside::LiveSay`]), for Live as the user's words: sent
    /// once the session is ready. Why not, when Live is off.
    pub(super) fn live_say(&mut self, client: &str, text: String) -> Result<(), String> {
        let Some(on) = self.live_mode.on.as_mut().filter(|on| on.front) else {
            return Err("Live is off: turn it on first.".into());
        };
        on.typed.push(text.clone());
        self.record(
            json!({"kind": "outside", "event": "live_say", "client": client, "text": text}),
        );
        self.live_typed();
        Ok(())
    }

    /// Sends the typed words that wait, once the session is ready: each goes as a turn of the
    /// user's, and does what an utterance does that began and ended just now.
    fn live_typed(&mut self) {
        let Some(on) = self
            .live_mode
            .on
            .as_mut()
            .filter(|on| on.link.ready && !on.typed.is_empty())
        else {
            return;
        };
        for text in std::mem::take(&mut on.typed) {
            let Some(on) = self.live_mode.on.as_mut() else {
                return;
            };
            let now = Instant::now();
            // As when the user speaks: what the model says now is not passed on (a turn sent
            // cuts the model's own), a stop is lifted, and the job's next action waits for what
            // the model makes of the words.
            on.activity = now;
            on.silent_until = None;
            on.stopped = None;
            on.unanswered = true;
            on.unwritten = false;
            on.own = Own::default();
            on.muted = on.speaking;
            on.heard = None;
            on.aloud = None;
            on.utterances += 1;
            let id = format!("live-{}-w{}", on.n, on.utterances);
            self.talk_spoken_over();
            self.live_send_list("typed");
            let on = self.live_mode.on.as_mut().expect("seen above");
            // What happened before the words is what they are about: "go on" is said to a pause.
            let notes = on.told.take_notes(now);
            self.live_tells(notes, Vec::new());
            let on = self.live_mode.on.as_mut().expect("seen above");
            on.turn(text.clone());
            self.live_drop("typed");
            self.live_happens(Happened::Typed(text.clone()));
            self.live_words(Speaker::User, id, text.clone(), true);
            self.live_stop_word(&text);
        }
    }

    /// The actions of a call that came at `arrived`, on the frame the model had been shown when
    /// it decided; or why none of them runs.
    fn live_plan(&self, commands: &[String], arrived: Instant) -> Result<(Basis, Plan), Refusal> {
        let on = self.live_mode.on.as_ref().expect("Live is on");
        let agent = &self.agents[self.live_mode.agent.expect("Live is on")];
        let first = commands.first();
        if on.stopped.is_some() {
            return Err(Refusal::of(
                first,
                "the user stopped you or took the mouse and the keyboard after you decided \
                 this. Nothing runs until they ask again.",
                say!("live.stopped"),
            ));
        }
        if commands.is_empty() {
            return Err(Refusal::of(
                None,
                format!("`commands` is a list of one to {COMMANDS} command lines."),
                Wording::default(),
            ));
        }
        if commands.len() > COMMANDS {
            return Err(Refusal::of(
                first,
                format!(
                    "a call runs at most {COMMANDS} commands, and this one has {}. Give the others in \
                     the calls after it.",
                    commands.len()
                ),
                say!("live.too_many"),
            ));
        }
        if let Some(why) = self.live_may_not_act() {
            return Err(Refusal::of(first, why, say!("live.not_now")));
        }
        let working = self.live() && !self.live_acts();
        if working && on.back {
            return Err(Refusal::of(
                first,
                "the working agent is at a job and has the mouse and the keyboard. Stop it \
                 first with `delegate`, or wait until its job is over.",
                say!("live.agent_at_work"),
            ));
        }
        if working {
            return Err(Refusal::of(
                first,
                "another agent is working on a task of the user's and has the mouse and the \
                 keyboard. Tell the user; they can stop that task first.",
                say!("live.task_under_way"),
            ));
        }
        let Some(seen) = &on.seen else {
            return Err(Refusal::of(
                first,
                "you have not been shown the screen yet. Try again in a moment.",
                say!("live.unseen"),
            ));
        };
        // The call names no frame. The model cannot have decided on one that went up just
        // before its call came: it had the one before, and from that one the gate sees what
        // has changed since.
        let basis = match (&on.looked, &on.seen_before, on.frame_sent) {
            (Some(looked), ..) if !looked.newest => looked.basis.clone(),
            (None, Some(before), Some(sent)) if arrived < sent + UNSEEN => before.clone(),
            _ => seen.clone(),
        };
        let decided = on.looked.as_ref().map_or(arrived, |looked| looked.at);
        let space = Space {
            points: agent.points,
            image: basis.geometry.image,
            from: [0.0; 2],
        };
        let mut planned = Vec::new();
        let mut looks: Vec<(String, Wanted)> = Vec::new();
        let mut confirm = None;
        for line in commands {
            if let Some(why) = self.world.numbers.no_text(line) {
                let user = say!("live.no_text");
                return Err(Refusal::of(Some(line), why, user));
            }
        }
        let numbers = &self.world.numbers;
        let lines: Vec<String> = (commands.iter())
            .flat_map(|line| numbers.lines_of(line))
            .collect();
        for line in &lines {
            if let Some(own) = self.own_look(line) {
                looks.push((line.clone(), own));
                continue;
            }
            if let Some(why) = self.config.lacking(line) {
                let user = say!("live.no_command");
                return Err(Refusal::of(Some(line), format!("{why}."), user));
            }
            // A number stands for the same control for as long as its window is in front: it is
            // looked up on the newest frame, where the control is now.
            let (command, numbered) = match parse(line, &space) {
                Ok(Some(Command::Numbered { target, act })) => {
                    let then = basis.numbers.max(on.list.numbers(decided));
                    let control = self.world.numbers.meant(target.number, then);
                    let want = Want::numbered(target.number, target.name.as_deref(), control);
                    let newest = self.world.frame.as_ref().expect("the model saw one");
                    let action = act.at(want.at);
                    let numbered = Some((want, Basis::of(newest)));
                    (Ok(Some(Command::Act(action))), numbered)
                }
                command => (command, None),
            };
            match command {
                Ok(Some(Command::Zoom(_) | Command::Recent))
                    if self.live_observation() == Observation::A11yTree =>
                {
                    return Err(Refusal::of(
                        Some(line),
                        format!("`{line}` answers with a picture, and you are shown none."),
                        say!("live.no_pictures"),
                    ));
                }
                Ok(Some(Command::Find(_)))
                    if self.live_observation() == Observation::Screenshot =>
                {
                    return Err(Refusal::of(
                        Some(line),
                        format!("`{line}` {}.", shown::NO_FIND),
                        say!("live.no_list"),
                    ));
                }
                Ok(Some(Command::Zoom(rect))) => looks.push((line.clone(), Wanted::CloseUp(rect))),
                Ok(Some(Command::Find(words))) => {
                    looks.push((line.clone(), Wanted::Control(words)));
                }
                Ok(Some(Command::Act(action))) => {
                    planned.push(Planned {
                        line: line.clone(),
                        action,
                        confirm: confirm.take(),
                        numbered,
                    });
                }
                Ok(Some(Command::Confirm(text))) => confirm = Some(text),
                Ok(Some(Command::Recent)) => {
                    return Err(Refusal::of(
                        Some(line),
                        "`recent` goes alone in a call: it shows you the frames of the last 10 s \
                         that changed, and does nothing on the screen.",
                        say!("live.recent_alone"),
                    ));
                }
                Ok(_) => {
                    return Err(Refusal::of(
                        Some(line),
                        self.config.told(format!(
                            "`{line}` is not for this tool: it takes actions and `confirm`. \
                             What you have to say, you say aloud."
                        )),
                        say!("live.not_an_action"),
                    ));
                }
                Err(error) => {
                    return Err(Refusal::of(
                        Some(line),
                        format!("`{line}`: {}.", error.0),
                        say!("live.unreadable"),
                    ));
                }
            }
        }
        if !looks.is_empty() {
            // What it would do before it has seen what they show is a guess.
            let acts = !planned.is_empty() || confirm.is_some();
            return match Wanted::not_together(&looks, acts) {
                Some((why, user)) => Err(Refusal::of(first, why, user)),
                None => Ok((basis, Plan::Look(looks))),
            };
        }
        if confirm.is_some() || planned.is_empty() {
            return Err(Refusal::of(
                first,
                "a `confirm` goes before the command it asks about, in the same call.",
                say!("live.unreadable"),
            ));
        }
        Ok((basis, Plan::Act(planned)))
    }

    /// Answers a call that only looked: what that showed goes to the model with what became of each line.
    fn live_looked(&mut self, call: &Pending, lines: &[(String, Result<Look, String>)]) {
        let of = For::Live(call.reply_id.clone());
        for (text, jpeg) in self.showed(&of).pictures() {
            self.live_shows(text, jpeg);
        }
        let output: Vec<String> = (lines.iter())
            .map(|(line, look)| {
                let outcome = match look {
                    Err(why) => format!("not taken: {why}"),
                    Ok(look) => self.look_outcome(*look, "shown to you with this result"),
                };
                format!("`{line}` -> {outcome}")
            })
            .collect();
        self.looks_done(&of);
        self.live_answer(call, output.join("\n"));
    }

    /// A picture with a call's result, and what it says of it.
    fn live_shows(&self, text: String, jpeg: Bytes) {
        self.record(json!({"kind": "live", "event": "picture", "text": text}));
        let on = self.live_mode.on.as_ref().expect("its call is open");
        let _ = on.link.input.send(LiveIn::Picture { text, jpeg });
    }

    /// The tool's response to a call, which is then over. That of one that acts ends with the list
    /// of the controls, when it is not as the model has it.
    fn live_answer(&mut self, call: &Pending, output: String) {
        // The response is in English, and a model that has just read one goes on in it, also with a
        // user who speaks Chinese all the time.
        let mut lines = self.live_mode.on.iter().flat_map(|on| on.talk.iter().rev());
        let last_words = lines.find(|line| line.who == Speaker::User);
        let last_words = last_words.map(|line| {
            let words = line.text.trim().chars();
            words.take(LAST_WORDS).collect::<String>()
        });
        let mut record = json!({
            "kind": "live",
            "event": "result",
            "call": call.call,
            "reply_id": call.reply_id,
            "output": output,
            "ms": (Instant::now() - call.arrived).as_millis() as u64,
        });
        if let Some(words) = &last_words {
            record["last_words"] = json!(words);
        }
        self.record(record);
        self.live_tells_before_the_result();
        let list = match call.acts {
            true => {
                self.live_counts(call);
                self.live_shows_what_came_of_it();
                self.live_list("result")
            }
            false => None,
        };
        let mut output = match list {
            Some(list) => format!("{output}\n\n{list}"),
            None => output,
        };
        if let Some(words) = last_words {
            output.push_str(&format!(
                "\n\n(The user's last words: {words:?}. If you speak now, speak their language.)"
            ));
        }
        if let Some(on) = self.live_mode.on.as_mut() {
            on.activity = Instant::now();
            on.owes = true;
            let _ = on.link.input.send(LiveIn::ToolResult {
                call: call.call.clone(),
                name: call.name.clone(),
                output,
            });
        }
    }

    /// Whether the newest frame shows something else than the one the model was shown last, and may go
    /// to it. Nothing of a hidden screen does (`hidden.rs`).
    fn live_has_a_new_frame(&self) -> bool {
        let shown = |on: &On| on.link.ready && on.changed && (on.front || self.live_works());
        self.live_mode.on.as_ref().is_some_and(shown)
            && !self.screen_hidden()
            && self.world.frame.is_some()
    }

    /// Passes the newest frame on to the model.
    fn live_shows_the_screen(&mut self, now: Instant) {
        let observation = self.live_observation();
        let frame = self.world.frame.as_ref().expect("the caller saw one");
        let on = self.live_mode.on.as_mut().expect("the caller saw it on");
        on.seen_before = on.seen.take();
        if let Some(looked) = on.looked.as_mut() {
            looked.newest = false;
        }
        on.seen = Some(Basis::of(frame));
        on.frame_sent = Some(now);
        on.changed = false;
        // A model that is shown no pictures knows the screen from the list.
        if observation == Observation::A11yTree {
            return;
        }
        let frame_id = frame.meta.frame_id;
        let picture = self.shown(observation);
        let on = self.live_mode.on.as_mut().expect("seen above");
        let _ = on.link.input.send(LiveIn::Frame(picture));
        on.frames += 1;
        on.link.frames += 1;
        self.record(json!({"kind": "live", "event": "frame", "frame_id": frame_id}));
    }

    /// The model goes on from the result of its commands: it has the screen as they left it with that,
    /// however soon that is after the frame before. Told of them only, it guesses (it did none of 13
    /// lists of six buttons to its end).
    fn live_shows_what_came_of_it(&mut self) {
        if self.live_has_a_new_frame() {
            self.live_shows_the_screen(Instant::now());
            // What it decides next it decides on this one.
            let on = self.live_mode.on.as_mut().expect("its call is open");
            on.seen_before = None;
        }
    }

    /// Keeps what became of a call in which the model acted by itself, or was to. What did not run
    /// because of the user or a task under way says nothing of what it can do.
    fn live_counts(&mut self, call: &Pending) {
        let CallState::Sent(actions) = &call.state else {
            return;
        };
        let stopped = |on: &On| on.stopped.is_some();
        if self.live() || self.live_mode.on.as_ref().is_some_and(stopped) {
            return;
        }
        let tracks = || {
            actions
                .iter()
                .filter_map(|(id, _)| self.world.actions.get(id))
        };
        let waits = |track: &&super::Track| matches!(track.action, Action::Wait { .. });
        if call.for_work || !actions.is_empty() && tracks().all(|track| waits(&track)) {
            return;
        }
        let came =
            tracks().any(|one| !waits(&one) && one.has_run() && one.has_changed() != Some(false));
        let lines: Vec<String> = (actions.iter())
            .map(|(id, line)| {
                let outcome = self.world.actions.get(id).and_then(super::Track::outcome);
                format!(
                    "`{line}` -> {}",
                    outcome.unwrap_or_else(|| "no result".into())
                )
            })
            .chain(call.unsent.iter().cloned())
            .collect();
        let on = self.live_mode.on.as_mut().expect("its call is open");
        on.own.in_vain = if came { 0 } else { on.own.in_vain + 1 };
        on.own.lines.extend(lines);
        let over = on.own.lines.len().saturating_sub(OWN_LINES);
        on.own.lines.drain(..over);
    }

    /// A call sends nothing more, because of `why`. One that had sent some of its actions is
    /// answered once it is known what became of them.
    fn live_ends_here(&mut self, mut call: Pending, why: &str) {
        match call.state {
            CallState::Waiting { going, sent, .. } if !sent.is_empty() => {
                let left = going.iter().filter_map(|one| one.not_run(why));
                call.unsent.extend(left);
                call.state = CallState::Sent(sent);
                let on = self.live_mode.on.as_mut().expect("its call is open");
                on.calls.push(call);
            }
            _ => self.live_answer(&call, format!("Nothing ran: {why}")),
        }
    }

    /// A call that will get no response: what it sent to the gate is taken back.
    fn live_take_back(&mut self, call: &Pending) {
        self.drop_review(&call.reply_id);
        match &call.state {
            CallState::Sent(_) => self.send(CoreMessage::Cancel(Cancel {
                target: CancelTarget::Reply {
                    reply_id: call.reply_id.clone(),
                },
            })),
            CallState::Looking(_) => self.looks_done(&For::Live(call.reply_id.clone())),
            CallState::Waiting { sent, going, .. } if !sent.is_empty() => {
                self.live_drop_going(going);
                self.send(CoreMessage::Cancel(Cancel {
                    target: CancelTarget::Reply {
                        reply_id: call.reply_id.clone(),
                    },
                }))
            }
            CallState::Judging => self.talk_withdraw(&call.reply_id),
            CallState::Locating(going) | CallState::Waiting { going, .. } => {
                self.live_drop_going(going);
            }
            CallState::Told | CallState::Consulting | CallState::Parked => {}
        }
    }

    pub(super) fn live_resolve(&mut self, owner: &str, why: String) {
        if let Some(on) = self.live_mode.on.as_mut()
            && let Some(n) = on.calls.iter().position(|c| c.reply_id == owner)
        {
            let call = on.calls.remove(n);
            self.live_answer(&call, why);
        }
    }

    pub(super) fn live_abandon_calls(&mut self, reason: Option<&str>) {
        let calls = match self.live_mode.on.as_mut() {
            Some(on) => std::mem::take(&mut on.calls),
            None => return,
        };
        for call in &calls {
            self.live_take_back(call);
            if let Some(reason) = reason {
                self.live_answer(call, reason.into());
            }
        }
    }

    /// Sends the actions of the calls that wait for the right to act once it is there, and answers
    /// the calls whose actions are over.
    fn live_calls(&mut self) {
        let Some(agent) = self.live_mode.agent else {
            return;
        };
        // At work the one it works for may have to hear first what came of its last call.
        if self.has_right(agent) && !self.live_waits_to_act() {
            self.live_sends();
        }
        // The calls all of whose actions are over, the screen at rest after those that ran.
        let over = |call: &&Pending| match &call.state {
            _ if self
                .desk
                .follow
                .as_ref()
                .is_some_and(|f| f.owner == call.reply_id) =>
            {
                false
            }
            CallState::Told
            | CallState::Waiting { .. }
            | CallState::Consulting
            | CallState::Parked
            | CallState::Judging
            | CallState::Locating(_) => false,
            CallState::Sent(actions) => actions
                .iter()
                .all(|(id, _)| self.world.actions.get(id).is_none_or(super::Track::known)),
            CallState::Looking(_) => !self.looks_wait(&For::Live(call.reply_id.clone())),
        };
        let Some(on) = self.live_mode.on.as_ref() else {
            return;
        };
        let over = on.calls.iter().filter(over);
        let over: HashSet<String> = over.map(|call| call.reply_id.clone()).collect();
        let on = self.live_mode.on.as_mut().expect("seen above");
        let done = on
            .calls
            .extract_if(.., |call| over.contains(&call.reply_id));
        let done: Vec<Pending> = done.collect();
        for call in done {
            if let CallState::Looking(lines) = &call.state {
                self.live_looked(&call, lines);
                continue;
            }
            let CallState::Sent(actions) = &call.state else {
                unreachable!("only a sent call or one that looked is over");
            };
            let told: Vec<_> = (actions.iter())
                .filter(|_| !call.for_work)
                .filter_map(|(id, line)| {
                    let track = self.world.actions.get(id)?;
                    let fin = track.fin.as_ref()?;
                    let text = track.since().map(|effect| effect.text.clone());
                    Some((line.clone(), fin.status, fin.reason, text))
                })
                .collect();
            for (line, status, reason, detail) in told {
                self.live_told(line, status, reason, detail.map(Into::into));
            }
            let mut lines: Vec<String> = actions
                .iter()
                .map(|(id, line)| {
                    let outcome = self
                        .world
                        .actions
                        .get(id)
                        .and_then(super::Track::outcome)
                        // A task began meanwhile and the session let go of what was open.
                        .unwrap_or_else(|| "no result: a task of the user's began".to_string());
                    format!("`{line}` -> {outcome}")
                })
                .collect();
            lines.extend(call.unsent.iter().cloned());
            if call.for_work {
                self.live_round_over(&call.reply_id, actions);
            }
            self.live_answer(&call, lines.join("\n"));
        }
    }

    // ---- what has become possible ----

    /// Called after every input: actions, the next frame, the idle limit, the state shown.
    pub(super) fn live_advance(&mut self) {
        let Some(on) = self.live_mode.on.as_mut() else {
            return;
        };
        if let Some(why) = on.failed.take() {
            return self.live_breaks(why);
        }
        self.live_locating();
        if let Some(on) = &self.live_mode.on {
            let consulting = |call: &&Pending| matches!(call.state, CallState::Consulting);
            let asked = on.calls.iter().filter(consulting);
            let asked: Vec<String> = asked.map(|call| call.reply_id.clone()).collect();
            let answers = asked.into_iter().map(|id| (self.query_answer(&id), id));
            for (answer, id) in answers.collect::<Vec<_>>() {
                if let Some(output) = answer {
                    self.live_resolve(&id, output);
                }
            }
        }
        self.live_calls();
        self.live_policy_wakes();
        self.live_typed();
        let now = Instant::now();
        // The user finished speaking a while ago and the model left the job alone: it goes on.
        let held_until = self
            .live_mode
            .on
            .as_ref()
            .and_then(|on| on.hold.as_ref()?.until);
        if held_until.is_some_and(|until| now >= until) {
            self.live_let_go();
        }
        let note_due = self.live_tell(now);
        // A parked worker observes locally. It does not need an open microphone,
        // an active video feed or an exception to Live's idle-off setting.
        let job = self.live() && !self.watching() && !self.paused();
        let works = self.live_works();
        let policy = self.own_policy().is_some();
        let on = self.live_mode.on.as_mut().expect("seen above");
        // A job the model can be asked about counts as something going on: Live stays on for
        // it, and the model is shown the screen as while an action of its own is under way. A call
        // that the team's own code has not answered does not: were it never to, Live would stay
        // on, and cost money, until somebody turned it off.
        let open = |call: &Pending| !matches!(call.state, CallState::Told);
        let active = on.user_speaking
            || on.speaking.is_some()
            || on.calls.iter().any(open)
            || (on.back && job)
            || works
            || policy;
        let mut wake = [held_until.filter(|until| now < *until), note_due]
            .into_iter()
            .flatten()
            .min();
        let every = if active { FRAME_ACTIVE } else { FRAME_IDLE };
        let due = on.frame_sent.map(|at| at + every);
        if self.live_has_a_new_frame() {
            match due.filter(|due| now < *due) {
                Some(due) => wake = Some(wake.map_or(due, |other: Instant| other.min(due))),
                None => self.live_shows_the_screen(now),
            }
        }
        self.live_lists();
        let work_due = self.live_tells_of_the_work(now);
        // Work that comes to nothing ends, and may end the task.
        let Some(on) = self.live_mode.on.as_mut() else {
            return;
        };
        let wake = wake.into_iter().chain(work_due).min();
        // The newest frame shows what the model was shown: actions are made from it, or the
        // frame they name would leave the gate's history while the screen stays as it is.
        if !on.changed
            && let (Some(seen), Some(frame)) = (on.seen.as_mut(), &self.world.frame)
            && seen.id != frame.meta.frame_id
        {
            seen.id = frame.meta.frame_id;
            seen.geometry = frame.meta.geometry;
            seen.captured_us = frame.meta.captured_us;
            seen.sent_us = frame.sent_us;
            seen.received = frame.received;
            if let Some(elements) = frame.meta.fresh_elements() {
                seen.screen.elements = Some(elements.clone());
            }
        }
        if active {
            on.activity = now;
        }
        let off_at = on.activity + on.idle_off;
        if now >= off_at {
            let idle = on.idle_off.as_secs();
            let quiet = say!("live.idle", time = super::task::pause::in_words(idle));
            return self.live_off(LivePhase::Off, Some(quiet));
        }
        let wake = wake.map_or(off_at, |due| due.min(off_at));
        if self.live_mode.timer.is_none_or(|at| at <= now || wake < at) {
            self.live_mode.timer = Some(wake);
            self.after(wake - now, Timer::Live);
        }
        let on = self.live_mode.on.as_ref().expect("seen above");
        let phase = if !on.link.ready {
            LivePhase::Connecting
        } else if !on.calls.is_empty() {
            LivePhase::Acting
        } else if on.speaking.is_some() && on.muted != on.speaking {
            LivePhase::Speaking
        } else {
            LivePhase::Listening
        };
        if phase != on.shown {
            self.live_state(phase, None);
        }
    }

    /// The Live timer went off; [`Session::live_advance`] does what is due.
    pub(super) fn live_timer(&mut self) {
        self.live_mode.timer = None;
    }

    // ---- to the shell ----

    fn live_state(&mut self, state: LivePhase, reason: Option<Wording>) {
        if let Some(on) = self.live_mode.on.as_mut() {
            on.shown = state;
        }
        self.record(json!({"kind": "live", "event": "state", "state": state, "reason": reason}));
        // The shell counts these against what the user turned on and off.
        if self.live_mode.on.as_ref().is_some_and(|on| !on.front) {
            return;
        }
        let _ = self.out.send(crate::ToShell {
            message: CoreMessage::LiveState(LiveState { state, reason }),
            block: Bytes::new(),
        });
    }

    /// Direct actions have no ordinary task text. The last user utterance, when
    /// available, gives a reviewer the request independently of the proposed input.
    pub(super) fn live_request(&self) -> Option<String> {
        let on = self.live_mode.on.as_ref()?;
        let words = on
            .talk
            .iter()
            .rev()
            .find(|line| matches!(line.who, Speaker::User))?;
        Some(words.text.chars().take(TALK_CHARS).collect())
    }

    /// One side's words; `typed` for the user's that were typed for them (`live_say`).
    fn live_words(&mut self, who: Speaker, id: String, text: String, typed: bool) {
        let mut record =
            json!({"kind": "live", "event": "words", "who": who, "id": id, "text": text});
        if typed {
            record["typed"] = json!(true);
        }
        self.record(record);
        if who == Speaker::User {
            self.working.said(&id, &text);
            // Words typed here are a client's.
            if !typed {
                self.memory_hears(&text);
            }
        }
        // Words that come while a stop holds were said before the pause.
        let paused = self.paused()
            && (who == Speaker::Agent
                || (self.live_mode.on.as_ref()).is_some_and(|on| on.stopped.is_none()));
        let under_review = self.live_mode.agent.is_some_and(|i| self.path(i).checked());
        if let Some(on) = self
            .live_mode
            .on
            .as_mut()
            .filter(|on| on.back || on.work.is_some() || under_review)
        {
            let last = on.talk.last_mut();
            match last.filter(|line| line.id == id && line.paused == paused) {
                Some(line) => line.text.push_str(&text),
                None => {
                    on.talk.push(Line {
                        who,
                        id: id.clone(),
                        text: text.clone(),
                        paused,
                    });
                    if on.talk.len() > TALK_LINES {
                        on.talk.remove(0);
                    }
                }
            }
        }
        if self.live_mode.on.as_ref().is_some_and(|on| on.front) {
            let _ = self.out.send(crate::ToShell {
                message: CoreMessage::LiveWords(LiveWords { who, id, text }),
                block: Bytes::new(),
            });
        }
        if paused && who == Speaker::User {
            self.talk_heard();
        }
    }

    /// What became of a command, for the user to see.
    fn live_told(
        &mut self,
        line: String,
        status: ReceiptStatus,
        reason: Option<Reason>,
        detail: Option<Wording>,
    ) {
        let _ = self.out.send(crate::ToShell {
            message: CoreMessage::LiveAction(LiveAction {
                line,
                status,
                reason,
                detail,
            }),
            block: Bytes::new(),
        });
    }

    /// Tells the shell to stop playing, when it may have voice queued, and the provider that this
    /// voice is not heard.
    fn live_drop(&mut self, by: &str) {
        let Some(on) = self.live_mode.on.as_mut().filter(|on| on.queued) else {
            return;
        };
        on.queued = false;
        // After a stop nothing of the reply is passed on any more; when the shell heard the user, it
        // may have been a noise, and the reply goes on.
        let for_good = by == "stop";
        let _ = on.link.input.send(LiveIn::Hushed { for_good });
        self.record(json!({"kind": "live", "event": "drop", "by": by}));
        let _ = self.out.send(crate::ToShell {
            message: CoreMessage::LiveDrop(LiveDrop {}),
            block: Bytes::new(),
        });
    }

    /// Live goes off: asked to, by itself, or with an error.
    pub(super) fn live_off(&mut self, state: LivePhase, reason: Option<Wording>) {
        if self.live_mode.on.is_none() {
            return;
        }
        self.live_drop("off");
        self.live_abandon_calls(None);
        self.live_let_go();
        self.own_policy_ends(&say!("why.live_off"));
        let on = self.live_mode.on.take().expect("seen above");
        on.link.reader.abort();
        // Bytes of 16-bit mono samples, at the microphone's rate and at the voice's 24 kHz.
        self.record(json!({
            "kind": "live",
            "event": "off",
            "on_s": (Instant::now() - on.began).as_secs_f64(),
            "mic_s": on.mic_bytes as f64 / 2.0 / f64::from(MIC_RATE),
            "voice_s": on.voice_bytes as f64 / 2.0 / 24_000.0,
            "frames": on.frames,
            "input_tokens": on.input_tokens,
            "output_tokens": on.output_tokens,
            "cost_usd": on.cost_usd,
        }));
        if on.front {
            self.live_state(state, reason);
            let agent = self.live_mode.agent.expect("it was on");
            self.config.talk.leave(talk::Left {
                model: self.agents[agent].config.model.clone(),
                handle: on.handle,
                lines: on.talk,
                at: Instant::now(),
            });
        }
    }
}

/// The end of the conversation as the working agent is given it with a job: the utterances
/// oldest first, each on a line of its own, the newest [`TALK_CHARS`] characters of them at
/// most, and what the model `did` of it itself. `None` when there is neither.
fn talk_for_the_job(talk: &[Line], did: &VecDeque<String>) -> Option<String> {
    let mut lines = Vec::new();
    let mut room = TALK_CHARS;
    for line in talk.iter().rev() {
        let text = line.text.trim();
        let length = text.chars().count();
        if text.is_empty() || length > room {
            break;
        }
        room -= length;
        let who = match line.who {
            Speaker::User => "User",
            Speaker::Agent => "Me",
        };
        lines.push(format!("{who}: {text}"));
    }
    if lines.is_empty() && did.is_empty() {
        return None;
    }
    lines.reverse();
    let mut text = format!(
        "I am the voice assistant the user talks with, and this job is theirs, handed to you \
         in my words. The end of our conversation before it, oldest first:\n{}",
        lines.join("\n")
    );
    if !did.is_empty() {
        let did: Vec<&str> = did.iter().map(String::as_str).collect();
        text.push_str(&format!(
            "\nWhat I did of it myself before, oldest first:\n{}\nGo on from what the screen shows, \
             and do nothing of it twice.",
            did.join("\n")
        ));
    }
    Some(text)
}

/// Whether a command line is `recent`, which has no point: any space reads it alike.
fn looks(line: &str) -> bool {
    let any = Space {
        points: Points::Pixels,
        image: [1, 1],
        from: [0.0; 2],
    };
    matches!(parse(line, &any), Ok(Some(Command::Recent)))
}

/// Why a session of the model ended, in words for the user.
fn ended(error: &ra_model::Error) -> Wording {
    say!("live.ended", why = error.words_with_kind("session"))
}
