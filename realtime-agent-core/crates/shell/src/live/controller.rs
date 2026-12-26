//! Live, on and off, between the microphone and the speakers ([`Audio`]) and the core, which holds
//! the session with the model. The Mac's `Shell/LiveController.swift`.
//!
//! Turning it on asks for the devices, and tells the core once they are open; from then on the
//! microphone's pieces and whether the user speaks go to the core, and the core's voice is played,
//! dropped on its word, and its state shown. It is off again when the user turns it off, when the
//! core says `off` or `error`, and when the microphone gives nothing. The first time it asks, and
//! starts only on a yes.

use std::rc::Rc;
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use ra_embed::{ShellCommand, ShellEvent};
use ra_protocol::{
    LiveAction, LiveMic, LiveMuted, LivePhase, LiveStart, LiveState, LiveStop, LiveUsage,
    LiveWords, Micros, Speaker, Status, StatusCode,
};
use ra_words::{Wording, say};

use super::mark::{Mark, Note};
use super::utterances::Utterances;
use super::{Audio, HEARD_RATE, Sound, Tell, VOICE_RATE};
use crate::executor::Core;

/// Whether the session that runs can turn Live on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prepared {
    /// Its configuration has Live's model and agent.
    Ready,
    /// It cannot, and the app starts a session that can, in which it turns Live on: the
    /// configuration lacked them, and has them now.
    Restarting,
    /// The configuration could not be given them; why, in words for the user.
    Failed(Wording),
}

/// What Live lacks to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lack {
    /// For the user.
    pub words: Wording,
    /// The page of Settings where it is given.
    pub page: &'static str,
}

/// What the user sees of Live.
#[derive(Debug, Clone, PartialEq)]
pub enum Shows {
    Mark(Mark),
    /// A piece of one side's words: the pieces with one `id` are one utterance.
    Words {
        who: Speaker,
        id: String,
        text: String,
    },
    /// What is missing, why Live went off, new devices.
    Say(Wording),
    Did(Note),
}

/// The app around it, on the one thread that Live is on.
pub trait Host {
    fn show(&self, shows: Shows);
    /// Why Live cannot be turned on now, as the core says.
    fn why_not(&self) -> Option<Wording>;
    /// What Live lacks before it can begin; without `devices` nothing is heard or played.
    fn missing(&self, devices: bool) -> Option<Lack>;
    fn open_settings(&self, page: &'static str);
    /// Whether the user said yes before to what Live sends and may cost.
    fn consented(&self) -> bool;
    fn keep_consent(&self);
    /// Asks the user; the answer comes to [`Live::answered`].
    fn ask_consent(&self);
    /// Makes sure the configuration has Live's model and agent, once the user has said yes.
    fn prepare(&self) -> Prepared;
    /// The way for what the devices tell on threads of their own to [`Live::heard`], with this
    /// number.
    fn way(&self, attempt: u64) -> Tell;
    /// Writes a short utterance down beside this thread; its text comes to [`Live::written`].
    /// Nothing comes of it where the speech model cannot run now.
    fn write_down(&self, samples: Vec<f32>);
    /// A clock that stands still while the computer sleeps.
    fn now_us(&self) -> Micros;
    /// Where the system lets the user choose the microphone, for a message.
    fn sound_settings(&self) -> Wording;
}

/// How Live is on, for the session that comes after this one to go on from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Left {
    uses: Uses,
    muted: bool,
}

/// What Live takes from the microphone and gives the speakers: the menu's Live has both, one that a
/// client turns on what it says ([`ShellCommand::LiveSwitch`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Uses {
    pub microphone: bool,
    pub speaker: bool,
    /// A client's switch, and not the user's own word.
    pub by_client: bool,
}

impl Uses {
    pub const BOTH: Self = Self {
        microphone: true,
        speaker: true,
        by_client: false,
    };
}

/// A microphone that has given nothing for this long, not even silence, gives nothing, though it is
/// open.
const NO_SOUND_US: Micros = 3_000_000;
/// The devices are given this long to open, at the start and again after they changed.
const OPEN_WITHIN_US: Micros = 10_000_000;
/// How long nobody has spoken and nothing was done before it counts as a pause: longer than the
/// model takes to answer.
const PAUSE_US: Micros = 5_000_000;

pub struct Live {
    audio: Box<dyn Audio>,
    core: Arc<dyn Core>,
    host: Rc<dyn Host>,
    /// Off, the model's words are only shown.
    aloud: bool,
    uses: Uses,
    mark: Mark,
    /// The times this ended Live and told the core, whose last word about each has not come yet.
    /// The core answers every start with one `off` or `error` in the end, and its commands come in
    /// order: all it says up to that word is about a Live that is over here.
    ended_here: u32,
    /// The user is being asked.
    asking: bool,
    /// When the microphone last gave something, or was opened.
    heard_at: Micros,
    /// Since when the devices are opening, or opening again. Until they are open nothing is due
    /// from the microphone, and the core's session with the model is not begun.
    opening_since: Option<Micros>,
    /// The core was told of the Live that is on.
    begun: bool,
    /// Counts the times the devices were asked for and let go of: what an opening tells after it
    /// was given up, or after a newer one was asked for, is nobody's.
    attempt: u64,
    utterances: Utterances,
    /// The Live that is on goes on from one in the session before.
    goes_on: bool,
    /// The microphone hears someone speak, muted or not.
    speaking: bool,
    /// When something last happened: somebody spoke, or Live did something.
    moved_at: Micros,
}

impl Live {
    pub fn new(
        audio: Box<dyn Audio>,
        core: Arc<dyn Core>,
        host: Rc<dyn Host>,
        aloud: bool,
    ) -> Self {
        Self {
            audio,
            core,
            host,
            aloud,
            uses: Uses::BOTH,
            mark: Mark::default(),
            ended_here: 0,
            asking: false,
            heard_at: 0,
            opening_since: None,
            begun: false,
            attempt: 0,
            utterances: Utterances::default(),
            goes_on: false,
            speaking: false,
            moved_at: 0,
        }
    }

    pub fn mark(&self) -> &Mark {
        &self.mark
    }

    fn send(&self, event: ShellEvent) {
        self.core.send(event, Bytes::new());
    }

    fn say(&self, words: Wording) {
        self.host.show(Shows::Say(words));
    }

    fn marked(&mut self) {
        self.moved_at = self.host.now_us();
        self.host.show(Shows::Mark(self.mark.clone()));
    }

    /// On when it is off, off when it is on.
    pub fn toggle(&mut self) {
        self.turn(!self.mark.is_on(), Uses::BOTH);
    }

    /// Whether a device is opened: there is something to hear or to play.
    fn uses_devices(&self) -> bool {
        self.uses.microphone || self.uses.speaker && self.aloud
    }

    /// On or off as asked, on as from the menu. Nothing changes when it is so already.
    pub fn turn(&mut self, on: bool, uses: Uses) {
        if on == self.mark.is_on() {
            return;
        }
        if !on {
            return self.end(Mark::default(), true);
        }
        if self.asking {
            return;
        }
        self.uses = uses;
        if !self.may() {
            return;
        }
        if !self.host.consented() {
            self.asking = true;
            return self.host.ask_consent();
        }
        self.prepare(None);
    }

    /// Whether it can be turned on now; says why when it cannot.
    fn may(&self) -> bool {
        if let Some(why) = self.host.why_not() {
            self.say(why);
            return false;
        }
        if let Some(missing) = self.host.missing(self.uses_devices()) {
            self.say(missing.words);
            self.host.open_settings(missing.page);
            return false;
        }
        true
    }

    /// The user's answer to what Live sends and may cost.
    pub fn answered(&mut self, yes: bool) {
        self.asking = false;
        if yes {
            self.host.keep_consent();
            self.prepare(None);
        }
    }

    pub fn left(&self) -> Option<Left> {
        self.mark.is_on().then_some(Left {
            uses: self.uses,
            muted: self.mark.muted,
        })
    }

    /// Live on again in the session after the one that it was on in, as it was there, muted too,
    /// and with the talk going on. The user has said yes to it already.
    pub fn go_on(&mut self, left: Left) {
        self.uses = left.uses;
        if self.may() {
            self.prepare(Some(left));
        }
    }

    fn prepare(&mut self, before: Option<Left>) {
        match self.host.prepare() {
            Prepared::Ready => self.start(before),
            // The session that follows turns Live on.
            Prepared::Restarting => {}
            Prepared::Failed(reason) => self.did_not_start(reason),
        }
    }

    fn did_not_start(&mut self, reason: Wording) {
        self.keep(&reason);
        self.mark = Mark::failed(reason);
        self.marked();
    }

    /// Why Live did not start or stopped on this side, for the session's records.
    fn keep(&self, reason: &Wording) {
        self.send(ShellEvent::Status(Status {
            code: StatusCode::LiveStopped,
            detail: Some(reason.clone()),
            permissions: None,
            allowed_apps: None,
        }));
    }

    /// Asks for the devices, which open in their own time: until then the mark says Connecting and
    /// the core hears nothing of it.
    fn start(&mut self, before: Option<Left>) {
        self.attempt += 1;
        self.begun = false;
        self.speaking = false;
        self.goes_on = before.is_some();
        self.mark = Mark::of(LivePhase::Connecting);
        // Nothing to hear and nothing to play: the core begins at once.
        if !self.uses_devices() {
            self.opening_since = None;
            self.marked();
            return self.begins();
        }
        self.opening_since = Some(self.host.now_us());
        if let Err(why) = self.audio.start(self.host.way(self.attempt)) {
            self.attempt += 1;
            self.opening_since = None;
            return self.did_not_start(why);
        }
        // Before anything is heard: what the user muted stays so in the session after.
        if before.is_some_and(|before| before.muted) {
            self.audio.mute(true);
            self.mark.muted = true;
        }
        self.marked();
    }

    fn begins(&mut self) {
        self.begun = true;
        self.send(ShellEvent::LiveStart(LiveStart {
            text_only: !self.uses.microphone,
            goes_on: self.goes_on,
            by_client: self.uses.by_client,
        }));
    }

    /// Mutes the microphone while Live is on, or lets it hear the user again; Live goes on with the
    /// rest, and always begins unmuted. What the user was saying ends there, as when they stop
    /// speaking.
    pub fn mute(&mut self, muted: bool) {
        if !self.mark.is_on() || self.mark.muted == muted {
            return;
        }
        if !self.uses.microphone {
            return self.say(say!("mcp.live_without_microphone"));
        }
        self.audio.mute(muted);
        if muted {
            self.speech_ends();
            // Nor is the sound kept from before it the beginning of what is said after.
            self.utterances.end();
        }
        self.mark.muted = muted;
        if self.begun {
            self.send(ShellEvent::LiveMuted(LiveMuted { muted }));
        }
        // Speech that began before the user unmuted it, as with a key pressed a moment late.
        if self.speaking && !muted {
            self.hears(true);
        }
        self.marked();
    }

    /// The session ends: Live goes off with it, without a word.
    pub fn stop(&mut self) {
        if self.mark.is_on() {
            self.end(Mark::default(), true);
        }
    }

    /// What the core says about Live; another command is nothing to it. What it still says of a
    /// Live that was ended here is dropped, also when the user has turned Live on again meanwhile.
    pub fn take(&mut self, command: ShellCommand) {
        if self.ended_here > 0 {
            if let ShellCommand::LiveState(LiveState {
                state: LivePhase::Off | LivePhase::Error,
                ..
            }) = command
            {
                self.ended_here -= 1;
            }
            return;
        }
        if !self.mark.is_on() {
            return;
        }
        match command {
            ShellCommand::LiveState(LiveState { state, reason }) => match state {
                LivePhase::Off => {
                    self.end(Mark::default(), false);
                    if let Some(reason) = reason {
                        self.say(reason);
                    }
                }
                LivePhase::Error => self.fail(reason.unwrap_or_else(|| say!("live.gone")), false),
                state => {
                    self.mark.state = state;
                    self.marked();
                }
            },
            ShellCommand::LiveAudio {
                rate,
                channels,
                pcm,
            } => {
                if (rate, channels) != (VOICE_RATE, 1) {
                    let why = say!(
                        "live.voice_rate",
                        rate = rate,
                        count = u32::from(channels),
                        plays = VOICE_RATE,
                    );
                    return self.fail(why, true);
                }
                if self.aloud && self.uses.speaker {
                    let pcm = STANDARD.decode(pcm).expect("the core wrote it");
                    self.audio.play(&pcm);
                }
            }
            ShellCommand::LiveDrop(_) => self.audio.hush(),
            ShellCommand::LiveWords(LiveWords { who, id, text }) => {
                self.host.show(Shows::Words { who, id, text });
            }
            ShellCommand::LiveUsage(LiveUsage { cost_usd, .. }) => {
                self.mark.cost_usd = cost_usd;
                self.marked();
            }
            ShellCommand::LiveAction(LiveAction {
                line,
                status,
                reason,
                detail,
            }) => self.host.show(Shows::Did(Note {
                line,
                status,
                reason,
                detail,
            })),
            _ => {}
        }
    }

    /// Ends Live when the devices have not opened in their time, or when the open microphone has
    /// gone quiet altogether. To be called about once a second while Live is on.
    pub fn check(&mut self) {
        if !self.mark.is_on() || !self.uses_devices() {
            return;
        }
        let now = self.host.now_us();
        let since = |at: Micros| now.saturating_sub(at);
        let settings = self.host.sound_settings();
        let why = match self.opening_since {
            Some(began) if since(began) >= OPEN_WITHIN_US => {
                let seconds = OPEN_WITHIN_US / 1_000_000;
                say!("sound.not_open", seconds = seconds, place = settings)
            }
            None if since(self.heard_at) >= NO_SOUND_US => {
                say!("sound.silent", place = settings)
            }
            _ => return,
        };
        self.fail(why, true);
    }

    /// Whether a change of the settings waits for a pause in the talk: the session that starts with
    /// it opens Live anew, which takes a moment, and goes on with the talk there ([`Self::go_on`]).
    pub fn holds_a_change(&self) -> bool {
        let quiet = self.host.now_us().saturating_sub(self.moved_at) >= PAUSE_US;
        let rests = self.mark.state == LivePhase::Listening && !self.mark.hearing;
        self.mark.is_on() && !(rests && quiet)
    }

    /// What the devices told, by the number of the way it came ([`Host::way`]).
    pub fn heard(&mut self, attempt: u64, sound: Sound) {
        if attempt != self.attempt {
            return;
        }
        match sound {
            Sound::Chunk(samples) => {
                self.heard_at = self.host.now_us();
                // With the microphone out, or muted, what it hears goes nowhere: it is open only for the
                // voice, whose echo is taken out with it.
                if self.mark.muted || !self.uses.microphone {
                    return;
                }
                self.utterances.chunk(&samples);
                let mic = ShellEvent::LiveMic(LiveMic {
                    rate: HEARD_RATE,
                    channels: 1,
                });
                self.core.send(mic, samples);
            }
            Sound::Unheard => self.heard_at = self.host.now_us(),
            Sound::Speaking(speaking) => {
                self.speaking = speaking;
                if !self.mark.muted && self.uses.microphone {
                    self.hears(speaking);
                    self.marked();
                }
            }
            Sound::Opened => {
                self.opening_since = None;
                self.heard_at = self.host.now_us();
                // Open again after a change, the core's session goes on.
                if !self.begun {
                    self.begins();
                    if self.mark.muted {
                        self.send(ShellEvent::LiveMuted(LiveMuted { muted: true }));
                    }
                }
            }
            Sound::Reopening => {
                self.opening_since = Some(self.host.now_us());
                self.speaking = false;
                self.speech_ends();
            }
            Sound::Changed(words) => {
                self.speaking = false;
                self.speech_ends();
                self.say(words);
            }
            Sound::Failed(why) => self.fail(why, true),
        }
    }

    /// The text of a short utterance that ended while Live was on, though it may come after.
    pub fn written(&self, text: String) {
        if self.mark.is_on() && !text.is_empty() {
            self.send(ShellEvent::LiveHeard { text });
        }
    }

    fn hears(&mut self, speaking: bool) {
        self.send(ShellEvent::LiveSpeech { speaking });
        self.mark.hearing = speaking;
        if let Some(samples) = self.utterances.speaking(speaking) {
            self.host.write_down(samples);
        }
    }

    /// The devices changed, or the microphone is muted, while the user was heard to speak. The
    /// detector will not say that the speech is over (a new device's begins with nobody speaking):
    /// the core would count the user as speaking for good, and Live would never turn itself off.
    fn speech_ends(&mut self) {
        if self.mark.hearing {
            self.hears(false);
            self.marked();
        }
    }

    /// Live ends by itself: the reason stays on the mark until the user tries again. One that began
    /// on this side also goes into the session's records; the core keeps its own.
    fn fail(&mut self, reason: Wording, here: bool) {
        if here {
            self.keep(&reason);
        }
        self.end(Mark::failed(reason), here);
    }

    /// Closes the devices, or gives their opening up, and shows `mark`; the core is told unless it
    /// was the one to end it, or was never told of a start.
    fn end(&mut self, mark: Mark, tell: bool) {
        self.attempt += 1;
        self.opening_since = None;
        self.audio.stop();
        self.utterances.end();
        if std::mem::take(&mut self.begun) && tell {
            self.send(ShellEvent::LiveStop(LiveStop {}));
            self.ended_here += 1;
        }
        self.mark = mark;
        self.marked();
    }
}
