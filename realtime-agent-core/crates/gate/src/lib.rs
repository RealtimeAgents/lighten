//! The action gate: the shell's decisions about who may act and which actions are posted.
//!
//! Every shell runs the same [`Gate`]. The shell feeds it what happens on the machine (frames,
//! the user's input, the executor's reports) and what the core sends, each with the time on the
//! shell's clock, and does what the returned [`Output`]s say. The gate posts nothing itself, reads
//! no clock and does no I/O, so it can be called from whichever thread saw the event.
//!
//! What it promises:
//! - It is the one record of the epoch and the holder. Every change of holder is a new epoch and
//!   a `holder` message.
//! - An action is handed to the executor only for the agent that holds the right, under the
//!   current epoch, one at a time, in the order of arrival, after passing every check twice:
//!   when it arrives and right before it is handed over.
//! - Every act gets a receipt. An accepted one gets `queued` and then exactly one last receipt;
//!   an act sent again with the same content gets its current receipt and never runs twice.
//! - Every applied action is followed by exactly one `settled`: when the screen came to rest
//!   after it, when nothing changed for a while after it, when the wait for that ran out, or, for
//!   a `wait`, at once.
//! - While the user holds the talk key nothing new is posted, and nothing stays down; what they
//!   said, typed or spoken, voids what the holder had sent before it.
//! - An action at a point whose picture changed waits while an earlier command of the same reply
//!   is still changing the screen, and is refused when what it is meant for is not there then.
//! - Text or a key after an `open` of the same reply waits for the screen to come to rest after
//!   the open and goes to the app that opened, or nowhere.
//! - The holder's third try in a row at one target, after two that showed no effect, the core's own
//!   second try among them, is refused ([`Settings::tries`]).
//! - What the user was asked about and did not say yes to is not posted for the rest of the task
//!   without a yes, whoever sends it again and whether or not it asks the same again
//!   (`unagreed.rs`).
//! - A yes is to what the user saw: when a field of the window holds something else by the time the
//!   action goes, they are asked again.
//! - A click goes to where its target is by then when that slid a little, and nowhere when it went
//!   further or another control has its place.
//! - The core hears of every question to the user, when it is put and once when it ends. With
//!   [`Settings::pre_authorized`] none is put: each counts as a yes given in advance, and the
//!   core hears of that instead.

mod check;
mod picture;
mod sure;
mod unagreed;

use std::collections::{HashMap, VecDeque};
use std::mem;
use std::sync::{Arc, Mutex};

use ra_protocol::keys::to_computer;
use ra_protocol::{
    Act, Action, AllowedApps, Asker, Cancel, CancelTarget, CaptureTarget, Changed, Configure,
    Confirm, Confirmation, ConfirmationState, Does, Effect, Element, ElementRole, Elements, Epoch,
    FrameId, Frontmost, Geometry, Holder, HolderReason, HolderRequest, Means, Micros, NotOn, Party,
    Platform, Point, Progress, Reason, Receipt, ReceiptStatus, Rect, Refused, RefusedReason,
    Settle, Settled, ShellMessage, Times, TypeMore, Way,
};
use ra_words::{Wording, say};

pub use picture::{Picture, Pictures};

use check::{points, reaches, reply_of, to_focus, window};
use picture::{changed_around, patch};
use sure::Sure;
use unagreed::{Meets, Unagreed};

/// How many ended actions of earlier epochs are remembered for resends.
const REMEMBERED_ACTIONS: usize = 4096;
/// How many replies that ended early are remembered.
const REMEMBERED_REPLIES: usize = 256;
/// A frame reaches the gate a little after its capture, so it can predate the newest applied
/// action; this many of the latest ones are kept to name the right one.
const REMEMBERED_APPLIED: usize = 16;
/// What changed on the screen this long before an action began, other than by our own actions,
/// changes by itself (a spinner, a blinking caret, a video): a change only there is not the
/// action's.
const BUSY_BEFORE_US: Micros = 1_000_000;
/// How far, in image pixels, a change may stray from an area that was already changing and
/// still be taken as that area's.
const BUSY_SLACK: f64 = 2.0;
/// A kept frame holds the history past its length at most this many times over: some 13 minutes of frames at
/// 5 a second with the default length.
const KEPT_HISTORY: usize = 8;
/// How long an action that needs the real pointer waits for the user to stop moving it, from when
/// the shell held it back: long enough for a pause in the user's work, short enough that the
/// model hears soon and can do it another way.
pub const POINTER_WAIT_US: Micros = 2_000_000;
/// How long an `open` waits at most for a frame that shows what its reply did before it: a changed
/// screen is captured about every 200 ms, and of one that did not change none may come.
const SHOWN_US: Micros = 500_000;

/// What the user or the shell sets; the core cannot change it.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// A request for the right to act is refused while the user's last input is more recent
    /// than this.
    pub user_quiet_ms: u32,
    /// An action is checked against the newest frame only while that frame is at most this old.
    pub frame_fresh_ms: u32,
    /// The automatic check of an action at a point looks for changes this far from the point
    /// on every side.
    pub target_margin_px: f64,
    /// How many frames the history keeps.
    pub frame_history: usize,
    /// Every question before an action, the model's `confirm` and the shell's own
    /// ([`Gate::needs_confirm`]), counts as a yes given in advance: none is shown, the executor is
    /// told the yes ([`Output::Allow`]) and the action is posted. The checks still apply. For
    /// benchmark and test runs whose task already grants what it asks for.
    pub pre_authorized: bool,
    /// The shell does each action without input events where it can, on the control itself
    /// ([`Post::background`]), and the user moving the pointer takes nothing from the agent
    /// unless the agent is using the pointer itself; a key, a button or a scroll still takes it.
    /// An action that needs the real pointer is never handed over while the user moves it: it
    /// waits up to [`POINTER_WAIT_US`] for the pointer to rest `user_quiet_ms`, then is refused
    /// ([`Gate::needs_pointer`]). Off: every action as input events, and the user's every move
    /// of the pointer is a takeover.
    pub act_in_background: bool,
    /// A click at a point that needs the real pointer borrows it ([`Post::borrow`]): it is
    /// handed over whatever the user's pointer is doing, the shell takes the pointer to the
    /// target, presses and puts it back where the user's hand has it by then, and the user
    /// moving the pointer meanwhile takes nothing; a key, a button or a scroll still takes the
    /// right at once. With the pointer at the target the shell asks once more
    /// ([`Gate::arrived`]). Off unless the user turns it on: such a
    /// click waits for the pointer to rest, as a drag, a hold and a scroll always do. Only with
    /// `act_in_background`.
    pub borrow_pointer: bool,
    /// The longest a key or a button stays down after an action of a policy's (one with a
    /// [`ra_protocol::Guard`]): the gate lets go of everything then, whatever the core does or
    /// fails to do, and refuses a policy's `hold_key` that would last longer. No model looks
    /// at each of a policy's actions, so nothing else would notice a key left down. A policy
    /// that lives says so by pressing the key again: its time begins anew, and nothing is posted.
    pub policy_hold_ms: u32,
    /// How many tries in a row at one target may show no effect, one the core makes by itself
    /// counted as well: the next is refused (`repeated`); 0 refuses none. A target is a control,
    /// or the points within `same_target_px` of each other.
    pub tries: u32,
    pub same_target_px: f64,
    /// How often the user is asked about one action that they leave unanswered, before it is
    /// refused until they say or do something; 0: without end.
    pub questions: u32,
    /// For this long after a message went out, the question before the same text goes out in the
    /// same window says so ([`Gate::needs_confirm_to_send`]); 0: it never does.
    pub same_text_ms: u32,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            user_quiet_ms: 500,
            frame_fresh_ms: 2000,
            target_margin_px: 24.0,
            frame_history: 512,
            pre_authorized: false,
            act_in_background: true,
            borrow_pointer: false,
            policy_hold_ms: 3000,
            tries: 2,
            same_target_px: 20.0,
            questions: 2,
            same_text_ms: 10 * 60 * 1000,
        }
    }
}

/// What the gate keeps of a captured frame. Frames are noted in the order of their ids, and
/// `changed` is against the frame noted before.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameNote {
    pub frame_id: FrameId,
    pub captured_us: Micros,
    pub geometry: Geometry,
    pub changed: Changed,
    /// Absent when the shell cannot tell.
    pub frontmost: Option<Frontmost>,
    /// The front window's controls, as the frame carries them: evidence a policy's decision
    /// may rest on ([`ra_protocol::Evidence::Control`]).
    pub elements: Option<Elements>,
}

/// The executor's report on the action it was handed.
#[derive(Debug, Clone, PartialEq)]
pub struct Posted {
    /// When the first event was posted; for an action without events, when it began.
    pub start_us: Micros,
    /// When the last event was posted; for an action without events, when it ended.
    pub end_us: Micros,
    pub outcome: Outcome,
    /// The keys and mouse buttons down afterwards.
    pub held: Vec<String>,
    /// How the shell carried it out; absent when it did nothing (an action it could not plan).
    pub way: Option<Way>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Every event was posted.
    Done,
    /// The system refused the events.
    Failed { detail: String },
    /// Stopped after an [`Output::Abort`].
    Interrupted { progress: Progress },
    /// A text the shell stopped by itself part of the way: the keyboard's focus is not where the
    /// text before it went any more, as `detail` says.
    FocusMoved { progress: Progress, detail: String },
    /// The shell would not carry it out, for a `reason` only the machine can tell: an `open` whose
    /// target names nothing there, or names a program; a click that would land in another app's
    /// window than it is meant for; text whose window no longer has the keyboard. Nothing was done.
    Refused { reason: Reason, detail: String },
    /// Done on the control itself, and what the shell read back says nothing happened: `detail`
    /// says what it read.
    NoEffect { detail: String },
}

/// What the user did with the mouse or the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    /// The pointer moved, with no button down.
    PointerMove,
    /// A button, a key, a scroll or a drag.
    Other,
}

/// The user's answer to a confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Yes,
    /// Yes, and to all of its kind until the next task: a question that offers it
    /// ([`About::whole_task`]).
    YesForTask,
    No,
    TimedOut,
}

/// What the shell does next, in the order given.
#[derive(Debug, Clone, PartialEq)]
pub enum Output {
    /// Send this to the core: a `holder`, `refused`, `receipt` or `settled`.
    Send(ShellMessage),
    /// Hand this action to the executor now, and report with [`Gate::posted`] when it ends.
    Post(Post),
    /// More of the text of the action at the executor, which was handed over with [`Post::more`]:
    /// it goes right after what the executor has.
    TypeMore(TypeMore),
    /// The model asks this before the action. Whether the shell itself would ask about it, and in
    /// which words, is to be known first, as for a post, and nothing of it is done: the shell answers
    /// as for one it holds back, with its own question or else with this one
    /// ([`Gate::needs_confirm`]), or says why the action cannot be done ([`Gate::posted`]).
    Judge {
        action_id: String,
        action: Action,
        geometry: Geometry,
        pid: Option<i64>,
        window: Option<u32>,
        confirm: Confirm,
    },
    /// The question about the action counts as answered yes, as if the user had said yes to
    /// `text`: tell the executor before the post that follows. Only with
    /// [`Settings::pre_authorized`].
    Allow { action_id: String, text: String },
    /// Ask the user about the action and answer with [`Gate::confirm_answered`].
    ShowConfirm { action_id: String, confirm: Confirm },
    /// Take the question back: the action will not run.
    HideConfirm { action_id: String },
    /// Stop the action at the executor before its next event. The executor still reports it.
    Abort { action_id: String },
    /// The borrowed click whose pointer has arrived ([`Gate::arrived`]) still passes the checks:
    /// the executor presses now.
    Press { action_id: String },
    /// Let go of these keys and mouse buttons.
    Release { keys: Vec<String> },
}

/// An action that passed every check.
#[derive(Debug, Clone, PartialEq)]
pub struct Post {
    pub action_id: String,
    pub action: Action,
    /// The basis frame's geometry: the action's points are in its image pixels.
    pub geometry: Geometry,
    /// The shell may do it without input events, on the control itself, where it can.
    pub background: bool,
    /// The shell may use the real pointer. When it may not, an action that needs it is held back
    /// before its first event ([`Gate::needs_pointer`]).
    pub pointer: bool,
    /// When it needs the real pointer, the shell borrows it for the length of the click and is
    /// not held back for it: the pointer goes to the target, the shell reports the arrival
    /// ([`Gate::arrived`]) and presses only when told to ([`Output::Press`]), then puts the
    /// pointer back where the user's hand has it by then.
    pub borrow: bool,
    /// The app it is meant for, by its process, when that is known: the one whose control its
    /// target is, or for keys and text the one with the keyboard. When another one is there now,
    /// the shell does nothing ([`Outcome::Refused`]).
    pub pid: Option<i64>,
    /// For keys and text: the window of that app the checks were made for.
    pub window: Option<u32>,
    /// Its text is not whole yet ([`Act::more`]): the rest follows with [`Output::TypeMore`], and
    /// the executor reports when it has typed the last of it.
    pub more: bool,
    /// What a Space does not press, should it have the keyboard: the gate knows of that only what the
    /// agent did for it.
    pub not_on: Vec<NotOn>,
}

#[derive(Debug)]
struct Known {
    act: Act,
    /// The receipt as last sent, with the times filled in since.
    receipt: Receipt,
    /// How long the user has been asked about it, in questions answered: that time does not
    /// age a policy's decision ([`ra_protocol::Guard::expires_us`]).
    asked_us: Micros,
    /// When the question being shown about it was put.
    shown_us: Option<Micros>,
    /// The shell has said what it would ask itself before it ([`Output::Judge`]).
    judged: bool,
    /// The `open` before it in its reply, when it goes to the keyboard's focus: it is meant for
    /// what that opens, not for the window its basis frame shows.
    after_open: Option<String>,
    /// For an `open`: the window the first such action after it was allowed in.
    typed_in: Option<(i64, u32)>,
    /// The message it sends, as the shell says when it asks about it, and, when the same went out
    /// there shortly before, that it did, in words for the user and for whoever sent the action.
    sends: Option<String>,
    again: Option<String>,
}

/// A message that went out: its text, the app and the window it was sent in, and when.
#[derive(Debug)]
struct Sent {
    text: String,
    window: Option<(i64, u32)>,
    at_us: Micros,
}

/// A stretch of time in words: `40 seconds`, `3 minutes`.
fn ago(us: Micros) -> Wording {
    match us / 1_000_000 {
        seconds @ 0..60 => say!("time.seconds", count = seconds.max(1)),
        seconds => say!("time.minutes", count = seconds / 60),
    }
}

/// Where the first action in the queue stands with its confirmation.
#[derive(Debug)]
enum Asked {
    No,
    /// The shell is showing this question, with this window in front as it was put.
    Shown(Asker, Confirm, Option<Frontmost>),
    /// The user said yes and the action has not been handed over yet.
    Yes,
}

/// The window in front as the user saw it, and what its fields hold: the kind, the name and the value
/// of each.
#[derive(Debug, Clone, PartialEq)]
struct Saw {
    window: (i64, u32),
    fields: Vec<Field>,
    /// The window has more than the frame lists, perhaps more fields.
    truncated: bool,
}

type Field = (ElementRole, Option<String>, Option<String>);

#[derive(Debug)]
struct Posting {
    action_id: String,
    epoch: Epoch,
    /// It is there to be judged and not to be done ([`Output::Judge`]).
    judged: bool,
    /// How far from its point the click goes ([`Gate::slid`]).
    slid: Point,
    /// Why the gate asked the executor to stop, if it did.
    abort: Option<Reason>,
    /// What the executor may use for it ([`Post::background`], [`Post::pointer`]).
    background: bool,
    pointer: bool,
    borrow: bool,
    /// Why the check at the borrowed pointer's arrival stopped it, in words for its receipt.
    stale: Option<String>,
    /// It was handed over with the user's yes, or with one given in advance.
    yes: bool,
    /// The gate let go of everything under it: a policy's keys had been down their longest.
    let_go: bool,
    /// Of a text the model is still writing ([`Act::more`]): how many bytes of it the executor
    /// has. `None` once it has them all.
    typed: Option<usize>,
}

/// The action at the front of the queue that the executor held back for the real pointer.
#[derive(Debug)]
struct PointerWait {
    action_id: String,
    /// When the executor first held it back.
    since_us: Micros,
    /// What needs the pointer, in the shell's words.
    why: String,
    /// Whether it may still be done in the background when it is handed over again.
    background: bool,
}

/// Why the gate hands an action over for input events only, in words for its record.
const BACKGROUND_OFF: &str = "acting in the background is off";
const NO_EFFECT_BEFORE: &str =
    "the same command, done through Accessibility just before, showed no effect";

/// Where the user's talk stands: from the talk key going down until what they said is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Talk {
    Quiet,
    /// Nothing new is posted until what the user says is known.
    Talking,
    /// The user stopped, took over or typed something since the talk key went down: what they
    /// said with it will not count, and nothing waits for it.
    Voided,
}

/// One action of an agent's, as far as the brake needs it.
#[derive(Debug)]
struct Try {
    action_id: String,
    /// The tries sent before the ones before them were over, as a reply's are, were decided on
    /// one look at the screen: they are one round.
    round: u64,
    action: Action,
    /// The control it was on, when the basis frame shows one, and no other of its kind and name.
    control: Option<Element>,
    /// The frame it was decided on.
    basis: FrameId,
    /// Its text is not whole yet.
    more: bool,
    /// When it arrived.
    began_us: Micros,
    /// Where the screen was changing by itself then.
    busy: Vec<Rect>,
    /// Whether the screen changed after it, once the core has said so.
    changed: Option<bool>,
}

/// The last rounds of the agent that acted last, since the user last did or said something,
/// oldest first. An agent that gives the right up after an action and asks for it again, as Live
/// does for every call of its tool, is counted on. Waits and releases are left out: neither
/// changes what is on the screen.
#[derive(Debug, Default)]
struct Tries {
    agent: String,
    list: Vec<Try>,
}

/// The wait for the screen to come to rest after an applied action.
#[derive(Debug)]
struct Watch {
    action_id: String,
    /// When the action's first event was posted.
    start_us: Micros,
    /// When the action's last event was posted.
    end_us: Micros,
    first_change_us: Option<Micros>,
    /// The capture time and id of the last changed frame so far.
    last_change: Option<(Micros, FrameId)>,
    /// Where the screen was changing before the action began.
    busy: Vec<Rect>,
}

impl Watch {
    /// Whether a frame changed the screen in a way the action may have: somewhere other than
    /// where it was changing before the action.
    fn counts(&self, changed: &Changed) -> bool {
        changed_beyond(changed, &self.busy)
    }
}

/// Whether a frame's change reaches beyond the areas that were changing by themselves.
fn changed_beyond(changed: &Changed, busy: &[Rect]) -> bool {
    match changed {
        Changed::Everything {} => true,
        Changed::Nothing {} => false,
        Changed::Rects { rects } => rects.iter().any(|rect| beyond(rect, busy)),
    }
}

/// Whether a changed rectangle reaches beyond every area that was changing by itself: it lies
/// within none of them.
fn beyond(rect: &Rect, busy: &[Rect]) -> bool {
    !busy.iter().any(|busy| {
        rect.x >= busy.x - BUSY_SLACK
            && rect.y >= busy.y - BUSY_SLACK
            && rect.x + rect.w <= busy.x + busy.w + BUSY_SLACK
            && rect.y + rect.h <= busy.y + busy.h + BUSY_SLACK
    })
}

/// The keys a policy's action holds down.
fn held_by_policy(act: &Act) -> Option<&[String]> {
    match &act.action {
        Action::KeyDown { keys } | Action::HoldKey { keys, .. } if act.guard.is_some() => {
            Some(keys)
        }
        _ => None,
    }
}

/// Whether the talk key stops the action part of the way. Those made of many steps stop at the
/// next one: text between its pieces, a held key early, a key pressed many times between two
/// presses. The rest finish: a click or one key press is over in a few milliseconds, and a drag
/// let go of part of the way would drop what it carries in the wrong place.
fn stops_for_talk(action: &Action) -> bool {
    match action {
        Action::Type { .. } | Action::HoldKey { .. } => true,
        Action::Key { repeat, .. } => *repeat > 1,
        _ => false,
    }
}

/// The one record of who may act, and the queue of actions waiting to be posted.
#[derive(Debug)]
pub struct Gate {
    settings: Settings,
    allowed_apps: AllowedApps,
    platform: Platform,
    layout: u64,
    gap_us: Micros,
    settle: Settle,
    /// What the core has the shell capture.
    captured: Option<CaptureTarget>,
    /// Of what was decided on a frame only this display's counts, since the core went over to it.
    display: Option<u32>,
    /// The display the window in front is on ([`Gate::front_on`]).
    front: Option<u32>,

    epoch: Epoch,
    holder: Party,
    reason: HolderReason,
    since_us: Micros,
    stopped: bool,
    /// The shell cannot tell the user's input from its own: nobody may act.
    blind: bool,
    /// The shell sees the screen no more ([`Gate::screen_seen`]).
    dark: bool,
    /// The action the user just said yes to, until the executor is done with it.
    answered_yes: Option<String>,
    /// The question the shell asks before the action it held back can run.
    shell_asks: Option<(String, Confirm)>,
    /// What the user was asked about and did not say yes to.
    unagreed: Vec<Unagreed>,
    /// What the user said yes to for the rest of the task ([`Answer::YesForTask`]).
    for_task: Vec<Does>,
    /// What they said yes to last, while it answers the app's own question for it too.
    sure: Option<Sure>,
    /// The messages that went out within [`Settings::same_text_ms`], the oldest first.
    sent: VecDeque<Sent>,
    last_input_us: Option<Micros>,
    talk: Talk,
    /// Live holds the holder's next action back ([`Gate::hold`]).
    hold: bool,
    tries: Tries,

    frames: VecDeque<FrameNote>,
    /// Frames kept checkable ([`Gate::keep_frame`]), once for each keeper.
    kept: Vec<FrameId>,
    pictures: Option<Box<dyn Pictures>>,
    /// The last of them that were looked at.
    decoded: Mutex<VecDeque<(FrameId, Arc<Picture>)>>,
    /// The shell is asked first what it would ask itself ([`Gate::ask_the_shell_first`]).
    judges: bool,

    known: HashMap<String, Known>,
    /// The ids in `known` that have had their last receipt, oldest first.
    ended: VecDeque<String>,
    /// Accepted and not yet handed to the executor, in the order of arrival. A change of
    /// holder empties it, so what is in it is always of the current epoch and holder.
    queue: VecDeque<String>,
    /// The last `open` of a reply taken under this epoch: the reply and the action.
    last_open: Option<(String, String)>,
    asked: Asked,
    /// What the window held as the user was asked, once what was done before shows.
    saw: Option<Saw>,
    posting: Option<Posting>,
    /// The first event of the action posted last.
    last_start_us: Option<Micros>,
    /// What the executor last reported down, less what the gate had released since.
    held: Vec<String>,
    /// What has been down since an action of a policy's, and since when, or since when the
    /// policy last asked for it ([`Settings::policy_hold_ms`]).
    policy_held: Vec<(String, Micros)>,
    /// Replies that ended early, with the reason their later actions get.
    /// With the epoch each ended under.
    ended_replies: VecDeque<(String, Reason, Epoch)>,
    /// Applied actions and the time of their last event, oldest first.
    applied: VecDeque<(String, Micros)>,
    watches: Vec<Watch>,
    /// From the first event of each recent applied action to when its screen came to rest: what
    /// changed then was the action's doing.
    spans: VecDeque<(Micros, Micros)>,

    /// When the user last moved the pointer while the agent was not using it, acting in the
    /// background: such a move takes nothing, but the pointer is not the agent's until it rests.
    last_pointer_us: Option<Micros>,
    pointer_wait: Option<PointerWait>,
    /// The last command done in the background that showed no effect: the same command next is
    /// handed over for input events only.
    no_effect: Option<Action>,
    /// The action at the front of the queue whose target looks changed, but too early to say
    /// ([`Gate::too_early`]), and the frame that was last seen on.
    looks_changed: Option<(String, FrameId)>,
}

impl Gate {
    /// A gate with nobody holding the right to act, at epoch 1. `layout` is the display layout
    /// the shell starts under ([`ra_protocol::Hello::layout`]).
    pub fn new(settings: Settings, layout: u64, allowed_apps: AllowedApps, now: Micros) -> Gate {
        Gate {
            settings,
            allowed_apps,
            platform: Platform::Macos,
            layout,
            gap_us: 0,
            settle: Settle {
                quiet_ms: 0,
                timeout_ms: 0,
                no_change_ms: 0,
            },
            captured: None,
            display: None,
            front: None,
            epoch: 1,
            holder: Party::Nobody {},
            reason: HolderReason::Startup,
            since_us: now,
            stopped: false,
            blind: false,
            dark: false,
            answered_yes: None,
            shell_asks: None,
            unagreed: Vec::new(),
            for_task: Vec::new(),
            sure: None,
            sent: VecDeque::new(),
            last_input_us: None,
            talk: Talk::Quiet,
            hold: false,
            tries: Tries::default(),
            frames: VecDeque::new(),
            kept: Vec::new(),
            pictures: None,
            decoded: Mutex::default(),
            judges: false,
            known: HashMap::new(),
            ended: VecDeque::new(),
            queue: VecDeque::new(),
            last_open: None,
            asked: Asked::No,
            saw: None,
            posting: None,
            last_start_us: None,
            held: Vec::new(),
            policy_held: Vec::new(),
            ended_replies: VecDeque::new(),
            applied: VecDeque::new(),
            watches: Vec::new(),
            spans: VecDeque::new(),
            last_pointer_us: None,
            pointer_wait: None,
            no_effect: None,
            looks_changed: None,
        }
    }

    /// The epoch and the holder as they stand, as the message that announced them. The shell
    /// sends it once after `hello`.
    pub fn holder(&self) -> Holder {
        Holder {
            epoch: self.epoch,
            holder: self.holder.clone(),
            reason: self.reason,
            request_id: None,
            released: Vec::new(),
            dropped: Vec::new(),
            at_us: self.since_us,
        }
    }

    /// Keeps a frame checkable as an action's basis, past the history's length, until
    /// [`Gate::release_frame`]: for a client that acts seconds to minutes after it saw the frame.
    /// Every frame after it stays too, so that a change since is seen; once the history is
    /// [`KEPT_HISTORY`] times its length, its oldest frames go all the same. A frame kept twice is
    /// released twice. Returns false when the frame is not in the history.
    pub fn keep_frame(&mut self, frame_id: FrameId) -> bool {
        let known = self.frames.iter().any(|frame| frame.frame_id == frame_id);
        if known {
            self.kept.push(frame_id);
        }
        known
    }

    /// Lets go of a frame kept with [`Gate::keep_frame`]: it leaves the history as others do.
    pub fn release_frame(&mut self, frame_id: FrameId) {
        if let Some(at) = self.kept.iter().position(|id| *id == frame_id) {
            self.kept.swap_remove(at);
        }
    }

    /// The newest frame noted, if any.
    pub fn newest_frame(&self) -> Option<&FrameNote> {
        self.frames.back()
    }

    /// A frame of the history.
    pub fn frame_note(&self, frame_id: FrameId) -> Option<&FrameNote> {
        self.frames.iter().find(|frame| frame.frame_id == frame_id)
    }

    /// Whether the user stopped agents: no agent gets the right to act until they start again.
    pub fn stopped(&self) -> bool {
        self.stopped
    }

    /// The keys and mouse buttons the executor last reported down.
    pub fn held(&self) -> &[String] {
        &self.held
    }

    /// Takes the gap between actions and the settle limits from the core's `configure`. Until the
    /// first one there is no gap and no wait for rest. When it is another display that is captured
    /// from now on, what was decided on a frame of the one before is refused.
    pub fn configure(&mut self, configure: &Configure) {
        self.gap_us = Micros::from(configure.action_gap_ms) * 1000;
        self.settle = configure.settle;
        let target = configure.capture.target.clone();
        if let (Some(before), CaptureTarget::Display { id }) = (&self.captured, &target)
            && *before != target
        {
            self.display = Some(*id);
        }
        self.captured = Some(target);
    }

    /// The window in front is on this display from the next frame on: keys and text go to it, and
    /// one that is decided on the picture of another display is refused. `None` where the core
    /// does not go over to the window's display, and the user chose what it sees.
    pub fn front_on(&mut self, display: Option<u32>) {
        self.front = display;
    }

    /// The system the shell runs on, whose paths an `open` may name: a Mac's until it is said.
    pub fn set_platform(&mut self, platform: Platform) {
        self.platform = platform;
    }

    /// The user changed which apps actions may land on. Actions already queued are checked
    /// against the new setting when their turn comes.
    pub fn set_allowed_apps(&mut self, allowed_apps: AllowedApps) {
        self.allowed_apps = allowed_apps;
    }

    /// Lets the automatic check of an action at a point look at the frames' pictures. A change
    /// since the basis frame that reaches the point then refuses the action only when the
    /// picture around the point differs between the basis frame and the newest one, and what was
    /// at the point is not still there all the same. While an earlier command of its reply is
    /// still changing the screen, the action waits instead, no longer than for a screen to come to
    /// rest. Without pictures, or without the picture of either frame, any such change refuses it.
    pub fn set_pictures(&mut self, pictures: Box<dyn Pictures>) {
        self.pictures = Some(pictures);
    }

    /// Before a question of the model's is put to the user, the shell says from now on what it would ask
    /// itself about the action ([`Output::Judge`]). One question is put: the shell's where it has one,
    /// which tells what is sent, to whom and what is pressed, and the model's else.
    pub fn ask_the_shell_first(&mut self) {
        self.judges = true;
    }

    /// A frame was captured. Returns the latest action applied before the capture, for
    /// [`ra_protocol::Frame::last_action`].
    pub fn frame(&mut self, note: FrameNote, now: Micros) -> (Option<String>, Vec<Output>) {
        let last_action = self
            .applied
            .iter()
            .rev()
            .find(|(_, end_us)| *end_us < note.captured_us)
            .map(|(action_id, _)| action_id.clone());

        let timeout_us = Micros::from(self.settle.timeout_ms) * 1000;
        for watch in &mut self.watches {
            let after_the_action = watch.end_us < note.captured_us;
            if after_the_action
                && note.captured_us <= watch.end_us + timeout_us
                && watch.counts(&note.changed)
            {
                watch.first_change_us.get_or_insert(note.captured_us);
                watch.last_change = Some((note.captured_us, note.frame_id));
            }
        }

        self.frames.push_back(note);
        let length = self.settings.frame_history;
        while self.frames.len() > length {
            // A kept frame is checked against every frame after it, and against where the screen
            // was changing by itself in the second before it.
            let kept_from = self
                .kept
                .iter()
                .filter_map(|id| self.frames.iter().find(|frame| frame.frame_id == *id))
                .map(|frame| frame.captured_us.saturating_sub(BUSY_BEFORE_US))
                .min();
            let oldest = self
                .frames
                .front()
                .expect("the history is longer than its length");
            if kept_from.is_some_and(|from| oldest.captured_us >= from)
                && self.frames.len() <= length * KEPT_HISTORY
            {
                break;
            }
            let gone = self.frames.pop_front().expect("seen above").frame_id;
            self.kept.retain(|id| *id != gone);
        }

        let mut out = Vec::new();
        self.turn(now, &mut out);
        (last_action, out)
    }

    /// The display layout changed. An agent holding the right loses it; frames of the old layout
    /// can no longer be an action's basis.
    pub fn layout_changed(&mut self, layout: u64, now: Micros) -> Vec<Output> {
        let mut out = Vec::new();
        self.layout = layout;
        if matches!(self.holder, Party::Agent { .. }) {
            self.change_holder(
                Party::Nobody {},
                HolderReason::DisplaysChanged,
                None,
                Reason::LayoutChanged,
                now,
                &mut out,
            );
        }
        self.turn(now, &mut out);
        out
    }

    /// The user touched the mouse or the keyboard. An agent holding the right loses it to the
    /// user, and what the user is saying with the talk key will not count. Moving the pointer
    /// takes nothing, where any button, key or scroll does: acting in the background
    /// ([`Settings::act_in_background`]) unless the agent is using the pointer itself (an action
    /// handed over with it is at the executor, or a mouse button the agent pressed is down), while
    /// the user is being asked about an action (the pointer goes to the question's buttons), and
    /// while they hold the talk key (nothing is posted then). The shell leaves out the input that
    /// answers the question and the talk key's own.
    pub fn user_input(&mut self, input: Input, now: Micros) -> Vec<Output> {
        let mut out = Vec::new();
        let agent_pointer = self.posting.as_ref().is_some_and(|posting| posting.pointer)
            || self.held.iter().any(|name| name.starts_with("mouse_"));
        if self.settings.act_in_background && input == Input::PointerMove && !agent_pointer {
            // Nor does it count as the user's input for a request: what the agent does without
            // the pointer needs no quiet one. An action that needs it waits for it to rest.
            self.last_pointer_us = Some(self.last_pointer_us.map_or(now, |at_us| at_us.max(now)));
            self.turn(now, &mut out);
            return out;
        }
        self.note_input(now);
        // Once the user did something themselves, the same action may do what it did not.
        if input != Input::PointerMove {
            self.tries = Tries::default();
        }
        let is_there = input != Input::PointerMove;
        // The pointer moves to the question's buttons, and away from them after a yes by click:
        // neither takes the right from the action the user was asked about. Acting in the
        // background, that action gets the pointer only once the user's has rested, so a move
        // then is the user taking it back.
        let just_allowed = !self.settings.act_in_background
            && self.answered_yes.as_ref().is_some_and(|action_id| {
                self.queue.front() == Some(action_id)
                    || self
                        .posting
                        .as_ref()
                        .is_some_and(|posting| posting.action_id == *action_id)
            });
        let pointer_free =
            matches!(self.asked, Asked::Shown(..)) || just_allowed || self.talk == Talk::Talking;
        if matches!(self.holder, Party::Agent { .. })
            && !(pointer_free && input == Input::PointerMove)
        {
            self.void_talk();
            self.change_holder(
                Party::User {},
                HolderReason::UserInput,
                None,
                Reason::UserTakeover,
                now,
                &mut out,
            );
        }
        if is_there {
            self.user_is_there();
        }
        self.turn(now, &mut out);
        out
    }

    /// The stop key or button. Nobody holds the right, and no agent gets it until
    /// [`Gate::start_again`].
    pub fn stop_key(&mut self, now: Micros) -> Vec<Output> {
        self.stop(HolderReason::Stop, now)
    }

    /// Escape twice: the same as the stop key.
    pub fn escape_twice(&mut self, now: Micros) -> Vec<Output> {
        self.stop(HolderReason::Escape, now)
    }

    /// Two threads can report input a few microseconds out of order: the latest time stands.
    fn note_input(&mut self, now: Micros) {
        self.last_input_us = Some(self.last_input_us.map_or(now, |at_us| at_us.max(now)));
    }

    fn stop(&mut self, reason: HolderReason, now: Micros) -> Vec<Output> {
        let mut out = Vec::new();
        self.note_input(now);
        self.void_talk();
        self.tries = Tries::default();
        // A stop is announced even with nobody holding, so the core knows requests are
        // refused; a second stop has nothing left to say.
        if !self.stopped {
            self.stopped = true;
            self.change_holder(
                Party::Nobody {},
                reason,
                None,
                Reason::Stopped,
                now,
                &mut out,
            );
        }
        self.turn(now, &mut out);
        out
    }

    /// Whether the shell can still tell the user's input from its own. While it cannot, a
    /// takeover would go unseen, so nobody acts: an agent holding the right loses it, and
    /// requests are refused until the shell sees again.
    pub fn input_seen(&mut self, seen: bool, now: Micros) -> Vec<Output> {
        let mut out = Vec::new();
        self.blind = !seen;
        if self.blind && matches!(self.holder, Party::Agent { .. }) {
            self.change_holder(
                Party::Nobody {},
                HolderReason::Stop,
                None,
                Reason::Stopped,
                now,
                &mut out,
            );
        }
        self.turn(now, &mut out);
        out
    }

    /// Whether the shell sees the screen. From when it does not, what is queued waits, as nothing
    /// tells whether what it is for still stands there: it goes on the first frame from after that,
    /// of which this is told before [`Gate::frame`], or is refused once the last frame is too old to
    /// act on, as at any time.
    pub fn screen_seen(&mut self, seen: bool) {
        self.dark = !seen;
    }

    /// The user started again after a stop: requests can be granted again.
    pub fn start_again(&mut self) {
        self.stopped = false;
        self.user_is_there();
    }

    /// The talk key went down and the shell listens. Until [`Gate::utterance_ended`] no action is
    /// posted and no question is asked; what is queued waits. The action at the executor
    /// finishes if it is short and is stopped at its next step if it is long (text, a held key,
    /// a key pressed many times), and then the rest of its reply is dropped. Every key and
    /// button is let go of: now, or when the action at the executor ends.
    pub fn utterance_started(&mut self, now: Micros) -> Vec<Output> {
        let mut out = Vec::new();
        self.talk = Talk::Talking;
        match &mut self.posting {
            Some(posting)
                if posting.abort.is_none()
                    && stops_for_talk(&self.known[&posting.action_id].act.action) =>
            {
                posting.abort = Some(Reason::UserTalking);
                out.push(Output::Abort {
                    action_id: posting.action_id.clone(),
                });
            }
            // Letting go now would cut the action at the executor short: what it leaves down is
            // let go when it reports.
            Some(_) => {}
            None if !self.held.is_empty() => out.push(Output::Release {
                keys: mem::take(&mut self.held),
            }),
            None => {}
        }
        self.turn(now, &mut out);
        out
    }

    /// Live holds the holder's next action back while the user speaks to it, or lets it go on
    /// ([`ra_protocol::LiveHold`]). While held no action is posted and no question is asked;
    /// the action at the executor is finished, what is queued waits, no key is let go of and
    /// nothing is dropped, unlike under the talk key ([`Gate::utterance_started`]). The hold
    /// ends with `on` false, and by itself when the right to act changes hands or what the
    /// holder sent is voided: it was for that holder's next action.
    pub fn hold(&mut self, on: bool, now: Micros) -> Vec<Output> {
        self.hold = on;
        let mut out = Vec::new();
        self.turn(now, &mut out);
        out
    }

    /// What the user said with the talk key is known: words, or nothing (nothing was heard,
    /// they pressed Escape, the engine failed). Words void what the holder sent before them, as
    /// typed words do ([`Gate::user_typed`]); after nothing, what waited is posted as it would
    /// have been. Returns whether the words count: not when the user stopped, took over or
    /// typed something since the talk key went down. The shell gives the core only words that
    /// count.
    pub fn utterance_ended(&mut self, words: bool, now: Micros) -> (bool, Vec<Output>) {
        let mut out = Vec::new();
        let counts = words && self.talk != Talk::Voided;
        self.talk = Talk::Quiet;
        if counts {
            self.said(now, &mut out);
        }
        self.turn(now, &mut out);
        (counts, out)
    }

    /// The user submitted text. It lets agents act again after a stop, it voids what the user
    /// is saying with the talk key, and, while an agent holds the right, it voids what that
    /// agent sent before: the agent keeps the right under a new epoch (`user_said`), the action
    /// at the executor is stopped and the queue is dropped. The shell gives the core the text
    /// before it carries out the outputs, so that the core hears the words before the epoch
    /// that follows them.
    pub fn user_typed(&mut self, now: Micros) -> Vec<Output> {
        let mut out = Vec::new();
        self.void_talk();
        self.said(now, &mut out);
        self.turn(now, &mut out);
        out
    }

    /// Whether what the user is saying with the talk key will count: from
    /// [`Gate::utterance_started`] until [`Gate::utterance_ended`], unless a stop, a takeover or
    /// typed text voided it meanwhile. The shell passes the words heard so far to the core only
    /// while it holds.
    pub fn talking(&self) -> bool {
        self.talk == Talk::Talking
    }

    /// What the user is saying with the talk key will not count.
    fn void_talk(&mut self) {
        if self.talk == Talk::Talking {
            self.talk = Talk::Voided;
        }
    }

    /// Live hears the user speak. It takes nothing from the holder, whose model hears it too; it
    /// may well be to do the same again.
    pub fn user_spoke(&mut self) {
        self.tries = Tries::default();
        self.user_is_there();
    }

    /// The user said something new. It may well be to do the same again.
    fn said(&mut self, now: Micros, out: &mut Vec<Output>) {
        self.stopped = false;
        self.tries = Tries::default();
        if let Party::Agent { name } = &self.holder {
            let agent = Party::Agent { name: name.clone() };
            self.change_holder(
                agent,
                HolderReason::UserSaid,
                None,
                Reason::UserSaid,
                now,
                out,
            );
        }
        self.user_is_there();
    }

    /// The user answered the confirmation of `action_id`, or its time ran out. An answer for an
    /// action that is not being asked about changes nothing.
    pub fn confirm_answered(
        &mut self,
        action_id: &str,
        answer: Answer,
        now: Micros,
    ) -> Vec<Output> {
        let mut out = Vec::new();
        let asked_about = match &self.asked {
            Asked::Shown(by, question, front)
                if self.queue.front().is_some_and(|first| first == action_id) =>
            {
                Some((*by, question.clone(), front.clone()))
            }
            _ => None,
        };
        if let Some((by, question, front)) = asked_about {
            let known = self
                .known
                .get_mut(action_id)
                .expect("the action asked about is queued, so known");
            if let Some(shown_us) = known.shown_us.take() {
                known.asked_us += now.saturating_sub(shown_us);
            }
            let (reason, state) = match answer {
                Answer::Yes | Answer::YesForTask => (None, ConfirmationState::Yes),
                Answer::No => (Some(Reason::ConfirmDenied), ConfirmationState::No),
                Answer::TimedOut => (Some(Reason::ConfirmTimeout), ConfirmationState::TimedOut),
            };
            out.push(confirmation(
                action_id,
                state,
                by,
                question.text.clone(),
                now,
            ));
            // The model's own question may be about a Return in the app's window for it.
            if reason.is_some() || by == Asker::Shell {
                let front = front.filter(|_| reason.is_none());
                self.sure = front.and_then(|front| Sure::of(action_id, &question, front));
            }
            match reason {
                None => {
                    if answer == Answer::YesForTask {
                        let about = question.about.filter(|about| about.whole_task);
                        self.for_task.extend(about.map(|about| about.does));
                    }
                    self.asked = Asked::Yes;
                    self.answered_yes = Some(action_id.to_owned());
                }
                Some(reason) => {
                    let asked = mem::replace(&mut self.asked, Asked::No);
                    self.not_agreed(action_id, asked, Some(answer));
                    let refused = self.refuses(action_id);
                    self.queue.pop_front();
                    self.receipt(
                        action_id,
                        ReceiptStatus::Rejected,
                        Some(reason),
                        refused,
                        &mut out,
                    );
                    let reply_id = self.known[action_id].act.reply_id.clone();
                    self.drop_reply(reply_id, Reason::PriorRejected, now, &mut out);
                }
            }
        }
        self.turn(now, &mut out);
        out
    }

    /// The executor held back the action it was handed, before its first event: what the action
    /// lands on needs the user's word by the shell's own rule, whatever the model wrote. The
    /// action goes back to the front of the queue, and when its turn comes again the user is
    /// asked `confirm` in place of any question of the model's, as for a model's `confirm`: a
    /// yes hands it to the executor again, a no or no answer rejects it; pre-authorized, it is
    /// handed over again at once with the yes ([`Output::Allow`]). An action the gate had
    /// already asked to stop ends there, not run, and so does the rest of its reply. With no
    /// action at the executor it changes nothing.
    pub fn needs_confirm(&mut self, mut confirm: Confirm, now: Micros) -> Vec<Output> {
        let mut out = Vec::new();
        let Some(posting) = self.posting.take() else {
            return out;
        };
        self.answered_yes = None;
        let action_id = posting.action_id;
        match posting.abort {
            Some(reason) => self.end_held_back(&action_id, reason, now, &mut out),
            None => {
                self.queue.push_front(action_id.clone());
                let known = self.known.get_mut(&action_id);
                let known = known.expect("the action at the executor is known");
                known.judged = true;
                // It has none of its own.
                let asked = known
                    .act
                    .confirm
                    .as_ref()
                    .map(|confirm| confirm.text.as_str());
                let is_the_models = posting.judged
                    && confirm.about.is_none()
                    && asked == Some(confirm.text.as_str());
                if let Some(about) = &mut confirm.about {
                    about.whole_task = about.does.harmless();
                }
                self.shell_asks = (!is_the_models).then_some((action_id, confirm));
            }
        }
        self.turn(now, &mut out);
        out
    }

    /// The same for an action that sends the message `text`. When the same text went out in the
    /// same window shortly before ([`Settings::same_text_ms`]), the question says so and so does
    /// the action's last receipt. Nothing more is asked for it, and nothing refused.
    pub fn needs_confirm_to_send(
        &mut self,
        mut confirm: Confirm,
        text: String,
        now: Micros,
    ) -> Vec<Output> {
        let window = self.window_in_front();
        let within = Micros::from(self.settings.same_text_ms) * 1000;
        (self.sent).retain(|sent| now.saturating_sub(sent.at_us) < within);
        let before = (self.sent.iter().rev())
            .find(|sent| sent.text == text && sent.window == window)
            .map(|sent| now.saturating_sub(sent.at_us));
        if let Some(about) = &mut confirm.about {
            about.sent_before_s = before.map(|before| before / 1_000_000);
        }
        let before = before.map(ago);
        let again = before.map(|ago| say!("ask.same_text", time = ago));
        if let Some(again) = &again {
            confirm.text = confirm.text.then(again);
        }
        if let Some(posting) = &self.posting {
            let known = self.known.get_mut(&posting.action_id);
            let known = known.expect("the action at the executor is known");
            (known.sends, known.again) = (Some(text), again.map(Into::into));
        }
        self.needs_confirm(confirm, now)
    }

    fn window_in_front(&self) -> Option<(i64, u32)> {
        let front = self.frames.back()?.frontmost.as_ref()?;
        Some((front.pid, front.window.as_ref()?.id))
    }

    /// The executor held back the action it was handed, before its first event: it needs the
    /// real pointer, which it was not given ([`Post::pointer`]); `why` says what needs it. The
    /// action goes back to the front of the queue and is handed over again, with the pointer,
    /// once the user's pointer has rested `user_quiet_ms`; when that does not come within
    /// [`POINTER_WAIT_US`], it is refused (`user_using_mouse`, with `why`) and so is the rest of
    /// its reply. A yes it was handed over with stays with it. An action the gate had already
    /// asked to stop ends there, not run, as with [`Gate::needs_confirm`]. With no action at the
    /// executor it changes nothing.
    pub fn needs_pointer(&mut self, why: String, now: Micros) -> Vec<Output> {
        let mut out = Vec::new();
        let Some(posting) = self.posting.take() else {
            return out;
        };
        let action_id = posting.action_id;
        match posting.abort {
            Some(reason) => {
                self.answered_yes = None;
                self.end_held_back(&action_id, reason, now, &mut out);
            }
            None => {
                self.queue.push_front(action_id.clone());
                if posting.yes {
                    self.asked = Asked::Yes;
                }
                self.pointer_wait = Some(PointerWait {
                    action_id,
                    since_us: now,
                    why,
                    background: posting.background,
                });
            }
        }
        self.turn(now, &mut out);
        out
    }

    /// The executor has taken the borrowed pointer to the target of the click it was handed
    /// ([`Post::borrow`]) and has pressed nothing yet; `moved_us` is when it posted the move. The
    /// action is checked again, against the frames captured before the pointer moved: a frame
    /// from before the move can get here after the action was handed over, and what the
    /// pointer's own arrival changes at the target (a button that lights up under it) says
    /// nothing against the click. When it passes, the executor is told to press
    /// ([`Output::Press`]); when not, to stop ([`Output::Abort`]), and the action ends rejected
    /// with the check's reason once the executor reports. An action the gate had already asked
    /// to stop gets no answer; with no borrowed click at the executor it changes nothing.
    pub fn arrived(&mut self, moved_us: Micros, now: Micros) -> Vec<Output> {
        let Some(posting) = self
            .posting
            .as_ref()
            .filter(|posting| posting.borrow && posting.abort.is_none())
        else {
            return Vec::new();
        };
        let action_id = posting.action_id.clone();
        let known = &self.known[&action_id];
        // The pointer is where the target was as the click was handed over.
        let went = || match self.went_to(&known.act) {
            Some(by) if by != posting.slid => {
                Err((Reason::StaleTarget, "the target has slid".to_owned()))
            }
            _ => Ok(()),
        };
        let checked = self.check(&known.act, None, now, known.asked_us, Some(moved_us));
        match checked.and_then(|_| went()) {
            Ok(_) => vec![Output::Press { action_id }],
            Err((reason, detail)) => {
                let posting = self.posting.as_mut().expect("seen above");
                posting.abort = Some(reason);
                posting.stale = Some(detail);
                vec![Output::Abort { action_id }]
            }
        }
    }

    /// An action the executor held back after the gate had asked it to stop ends not run, with
    /// the rest of its reply. A change of holder always asks for a stop, so this covers an old
    /// epoch too.
    fn end_held_back(
        &mut self,
        action_id: &str,
        reason: Reason,
        now: Micros,
        out: &mut Vec<Output>,
    ) {
        let status = if reason == Reason::CancelledByCore {
            ReceiptStatus::Cancelled
        } else {
            ReceiptStatus::Dropped
        };
        self.receipt(action_id, status, Some(reason), None, out);
        let reply_id = self.known[action_id].act.reply_id.clone();
        self.drop_reply(reply_id, reason, now, out);
    }

    /// The executor finished with the action it was handed.
    pub fn posted(&mut self, report: Posted, now: Micros) -> Vec<Output> {
        let mut out = Vec::new();
        let Some(posting) = self.posting.take() else {
            return out;
        };
        let action_id = posting.action_id;
        self.answered_yes = None;
        self.was_done(&action_id, matches!(report.outcome, Outcome::Done));
        self.last_start_us = Some(report.start_us);
        self.held = report.held;
        let by_policy = self.known[&action_id].act.guard.is_some();
        if by_policy || !self.policy_held.is_empty() {
            let before = mem::take(&mut self.policy_held);
            let since = |key: &String| {
                (before.iter().find(|(known, _)| known == key))
                    .map_or(report.end_us, |(_, since)| *since)
            };
            self.policy_held = (self.held.iter())
                .map(|key| (key.clone(), since(key)))
                .collect();
        }
        // Nothing stays down after an action that was cut short (a drag's button, a chord's
        // modifier), by a stop or by an event the system refused, nor for a holder that is
        // gone. Let go first, so that the receipt says what is true after it.
        let cut_short = matches!(
            report.outcome,
            Outcome::Interrupted { .. } | Outcome::FocusMoved { .. } | Outcome::Failed { .. }
        );
        let talking = self.talk == Talk::Talking;
        if (cut_short || posting.epoch != self.epoch || talking) && !self.held.is_empty() {
            out.push(Output::Release {
                keys: mem::take(&mut self.held),
            });
        }
        // The gate's own reason stands where it asked for input events.
        let way = report.way.map(|way| match way.by {
            Means::Pointer | Means::Keyboard if !posting.background => Way {
                why: if self.settings.act_in_background {
                    NO_EFFECT_BEFORE
                } else {
                    BACKGROUND_OFF
                }
                .to_owned(),
                ..way
            },
            _ => way,
        });
        let background_failed = matches!(&way, Some(way) if way.by == Means::Accessibility)
            && matches!(
                report.outcome,
                Outcome::NoEffect { .. } | Outcome::Failed { .. }
            );
        let known = self
            .known
            .get_mut(&action_id)
            .expect("the action at the executor is known");
        if background_failed && posting.epoch == self.epoch {
            self.no_effect = Some(known.act.action.clone());
        }
        let receipt = &mut known.receipt;
        receipt.way = way;
        if !matches!(report.outcome, Outcome::Refused { .. }) {
            receipt.times.inject_start_us = Some(report.start_us);
            receipt.times.inject_end_us = Some(report.end_us);
        }

        match report.outcome {
            // Also when the gate asked for an abort that came too late: the events are out.
            Outcome::Done => {
                if let Some(text) = known.sends.take() {
                    let (window, at_us) = (self.window_in_front(), report.end_us);
                    self.sent.push_back(Sent {
                        text,
                        window,
                        at_us,
                    });
                }
                self.receipt(&action_id, ReceiptStatus::Applied, None, None, &mut out);
                if matches!(self.known[&action_id].act.action, Action::Wait { .. }) {
                    // A wait changes nothing itself, so there is no change of its own to wait
                    // for: the screen to look at is the one that is there when it ends.
                    out.push(Output::Send(ShellMessage::Settled(Settled {
                        action_id: action_id.clone(),
                        first_change_us: None,
                        settled_us: report.end_us,
                        frame_id: self.frames.back().map(|frame| frame.frame_id),
                        timed_out: false,
                        no_change: false,
                    })));
                } else {
                    let busy = self.busy_before(report.start_us);
                    let mut watch = Watch {
                        action_id: action_id.clone(),
                        start_us: report.start_us,
                        end_us: report.end_us,
                        first_change_us: None,
                        last_change: None,
                        busy,
                    };
                    // A frame captured after the last event can be here before the report is:
                    // its change is the action's too.
                    let timeout_us = Micros::from(self.settle.timeout_ms) * 1000;
                    let mut after = self.frames.iter().filter(|frame| {
                        report.end_us < frame.captured_us
                            && frame.captured_us <= report.end_us + timeout_us
                            && watch.counts(&frame.changed)
                    });
                    let first = after
                        .next()
                        .map(|frame| (frame.captured_us, frame.frame_id));
                    let last = after
                        .next_back()
                        .map(|frame| (frame.captured_us, frame.frame_id));
                    watch.first_change_us = first.map(|(at_us, _)| at_us);
                    watch.last_change = last.or(first);
                    self.watches.push(watch);
                }
                self.applied.push_back((action_id, report.end_us));
                if self.applied.len() > REMEMBERED_APPLIED {
                    self.applied.pop_front();
                }
            }
            // Like a rejection, it ends its reply: what came after it was meant for a screen it
            // did not bring (text for the field a click that failed never gave the keyboard).
            Outcome::Failed { detail } => {
                self.receipt(
                    &action_id,
                    ReceiptStatus::Failed,
                    Some(Reason::InjectionFailed),
                    Some(detail),
                    &mut out,
                );
                self.drop_reply(
                    self.known[&action_id].act.reply_id.clone(),
                    Reason::PriorRejected,
                    now,
                    &mut out,
                );
            }
            // Like a rejection at the gate, it ends its reply: what came after it was meant for
            // a screen it did not bring.
            Outcome::Refused { reason, detail } => {
                self.receipt(
                    &action_id,
                    ReceiptStatus::Rejected,
                    Some(reason),
                    Some(detail),
                    &mut out,
                );
                self.drop_reply(
                    self.known[&action_id].act.reply_id.clone(),
                    Reason::PriorRejected,
                    now,
                    &mut out,
                );
            }
            // Like a rejection, it ends its reply: what came after it was meant for a screen it
            // did not bring.
            Outcome::NoEffect { detail } => {
                self.receipt(
                    &action_id,
                    ReceiptStatus::Failed,
                    Some(Reason::NoEffect),
                    Some(detail),
                    &mut out,
                );
                self.drop_reply(
                    self.known[&action_id].act.reply_id.clone(),
                    Reason::PriorRejected,
                    now,
                    &mut out,
                );
            }
            // Like a rejection, it ends its reply: what came after it was meant for a text that is
            // whole.
            Outcome::FocusMoved { progress, detail } => {
                receipt.progress = Some(progress);
                let reply_id = known.act.reply_id.clone();
                self.receipt(
                    &action_id,
                    ReceiptStatus::Interrupted,
                    Some(posting.abort.unwrap_or(Reason::StaleTarget)),
                    Some(detail),
                    &mut out,
                );
                self.drop_reply(reply_id, Reason::PriorRejected, now, &mut out);
            }
            Outcome::Interrupted { progress } => {
                receipt.progress = Some(progress);
                let reply_id = known.act.reply_id.clone();
                match (posting.stale, posting.abort) {
                    // Stopped by the check at the borrowed pointer's arrival, before any press:
                    // a rejection, as at the gate.
                    (Some(detail), reason) => {
                        self.receipt(
                            &action_id,
                            ReceiptStatus::Rejected,
                            reason,
                            Some(detail),
                            &mut out,
                        );
                        self.drop_reply(reply_id, Reason::PriorRejected, now, &mut out);
                    }
                    (None, reason) => {
                        let detail = posting.let_go.then(|| {
                            format!(
                                "the gate let go of everything: a policy's keys had been down {} ms",
                                self.settings.policy_hold_ms
                            )
                        });
                        self.receipt(
                            &action_id,
                            ReceiptStatus::Interrupted,
                            reason,
                            detail,
                            &mut out,
                        );
                        // The reply's later actions were written for the screen the whole
                        // action would have left.
                        if let Some(reason) = reason {
                            self.drop_reply(reply_id, reason, now, &mut out);
                        }
                    }
                }
            }
        }

        self.turn(now, &mut out);
        out
    }

    /// Time passed. Call it often enough for the gap between actions and the settle limits to be
    /// kept: every few milliseconds while anything is queued or settling.
    pub fn tick(&mut self, now: Micros) -> Vec<Output> {
        let mut out = Vec::new();
        self.turn(now, &mut out);
        out
    }

    /// The core asks for the right to act for an agent, or gives it up.
    pub fn holder_request(&mut self, request: HolderRequest, now: Micros) -> Vec<Output> {
        let mut out = Vec::new();
        let agent_holds = matches!(self.holder, Party::Agent { .. });
        let to = match request.agent {
            Some(name) => Party::Agent { name },
            None => Party::Nobody {},
        };
        let for_agent = matches!(to, Party::Agent { .. });
        let quiet_us = Micros::from(self.settings.user_quiet_ms) * 1000;

        if to == self.holder || !for_agent && !agent_holds {
            // Nothing to change: the agent holds it already, or there is no agent to take it
            // from. The answer is the state as it stands.
            out.push(Output::Send(ShellMessage::Holder(Holder {
                request_id: Some(request.request_id),
                ..self.holder()
            })));
        } else if for_agent && (self.stopped || self.blind) {
            out.push(Output::Send(ShellMessage::Refused(Refused {
                request_id: request.request_id,
                reason: RefusedReason::Stopped,
            })));
        } else if for_agent
            && self
                .last_input_us
                .is_some_and(|at_us| now < at_us + quiet_us)
        {
            out.push(Output::Send(ShellMessage::Refused(Refused {
                request_id: request.request_id,
                reason: RefusedReason::UserActive,
            })));
        } else {
            self.change_holder(
                to,
                HolderReason::Requested,
                Some(request.request_id),
                Reason::NotHolder,
                now,
                &mut out,
            );
        }
        self.turn(now, &mut out);
        out
    }

    /// The core sends an action.
    pub fn act(&mut self, act: Act, now: Micros) -> Vec<Output> {
        let mut out = Vec::new();
        let action_id = act.action_id.clone();
        let reply_id = act.reply_id.clone();
        let mut receipt = Receipt {
            action_id: action_id.clone(),
            status: ReceiptStatus::Queued,
            reason: None,
            detail: None,
            times: Times {
                received_us: now,
                checked_us: None,
                inject_start_us: None,
                inject_end_us: None,
            },
            held: self.held.clone(),
            progress: None,
            way: None,
        };

        // The id comes before the epoch: an action sent again after the holder changed is
        // told what became of it, not that its sender no longer holds the right.
        if let Some(known) = self.known.get(&action_id) {
            if known.act == act {
                out.push(Output::Send(ShellMessage::Receipt(known.receipt.clone())));
                return out;
            }
            receipt.status = ReceiptStatus::Rejected;
            receipt.reason = Some(Reason::IdReused);
            receipt.detail = Some("the id belongs to an action with other content".to_owned());
            out.push(Output::Send(ShellMessage::Receipt(receipt)));
            self.drop_reply(reply_id, Reason::PriorRejected, now, &mut out);
            self.turn(now, &mut out);
            return out;
        }

        let ended_reply = self
            .ended_replies
            .iter()
            .find(|(ended, _, _)| Some(ended) == reply_id.as_ref())
            .map(|(_, reason, _)| *reason);
        let after_open = self
            .last_open
            .as_ref()
            .filter(|(reply, _)| Some(reply) == reply_of(&act) && to_focus(&act))
            .map(|(_, open)| open.clone());
        let refusal = if act.epoch != self.epoch {
            let detail = format!("epoch {} is not the current one, {}", act.epoch, self.epoch);
            Some((ReceiptStatus::Rejected, Reason::NotHolder, Some(detail)))
        } else if !matches!(&self.holder, Party::Agent { name } if *name == act.agent) {
            let detail = format!("{} does not hold the right to act", act.agent);
            Some((ReceiptStatus::Rejected, Reason::NotHolder, Some(detail)))
        } else if let Some(reason) = ended_reply {
            let status = match reason {
                Reason::CancelledByCore => ReceiptStatus::Cancelled,
                _ => ReceiptStatus::Dropped,
            };
            Some((status, reason, None))
        } else if self.brakes(&act, now) {
            receipt.times.checked_us = Some(now);
            // The reason says it all.
            Some((ReceiptStatus::Rejected, Reason::Repeated, None))
        } else {
            self.check(&act, after_open.as_deref(), now, 0, None)
                .err()
                .filter(|(reason, _)| *reason != Reason::StaleTarget || !self.too_early(&act, now))
                .map(|(reason, detail)| {
                    receipt.times.checked_us = Some(now);
                    (ReceiptStatus::Rejected, reason, Some(detail))
                })
        };

        let opens = matches!(act.action, Action::Open { .. })
            .then(|| reply_of(&act).cloned())
            .flatten();
        self.known.insert(
            action_id.clone(),
            Known {
                act,
                receipt,
                asked_us: 0,
                shown_us: None,
                judged: false,
                after_open,
                typed_in: None,
                sends: None,
                again: None,
            },
        );
        match refusal {
            None => {
                if let Some(reply) = opens {
                    self.last_open = Some((reply, action_id.clone()));
                }
                // At once, not at its turn: it may wait there for a long action to end. While the user
                // is asked nothing ends, and neither would the key's own release come.
                let asked = held_by_policy(&self.known[&action_id].act).unwrap_or_default();
                for (key, since) in &mut self.policy_held {
                    if asked.contains(key) && !matches!(self.asked, Asked::Shown(..)) {
                        *since = now;
                    }
                }
                self.queue.push_back(action_id.clone());
                self.receipt(&action_id, ReceiptStatus::Queued, None, None, &mut out);
            }
            Some((status, reason, detail)) => {
                self.receipt(&action_id, status, Some(reason), detail, &mut out);
                if status == ReceiptStatus::Rejected {
                    self.drop_reply(reply_id, Reason::PriorRejected, now, &mut out);
                }
            }
        }
        self.turn(now, &mut out);
        out
    }

    /// The core sends more of the text of an action ([`Act::more`]). What is still in the queue
    /// goes with its first text; what is at the executor follows it there, unless that was told to
    /// stop. For an action that is over, or was never taken, it changes nothing.
    pub fn more(&mut self, more: TypeMore, now: Micros) -> Vec<Output> {
        let mut out = Vec::new();
        if let Some(Known { act, receipt, .. }) = self.known.get_mut(&more.action_id)
            && receipt.status == ReceiptStatus::Queued
            && let Action::Type { text } = &mut act.action
        {
            text.push_str(&more.text);
            act.more = !more.last;
            let tries = &mut self.tries.list;
            if let Some(t) = tries.iter_mut().find(|t| t.action_id == more.action_id) {
                t.action = act.action.clone();
                t.more = act.more;
            }
        }
        self.turn(now, &mut out);
        out
    }

    /// Whether a policy asks for keys that it holds down already, all of them: nothing is to be
    /// posted.
    fn down_already(&self, act: &Act) -> bool {
        let down = |key| self.policy_held.iter().any(|(held, _)| held == key);
        act.confirm.is_none() && held_by_policy(act).is_some_and(|keys| keys.iter().all(down))
    }

    /// The brake: whether the act is refused because each of the last [`Settings::tries`] rounds
    /// of its agent tried the same target and showed no effect ([`Gate::no_effect_of`]). When
    /// not, it is noted as a try. Refused acts are none: the brake holds until the screen shows
    /// something, or the agent does something else.
    fn brakes(&mut self, act: &Act, now: Micros) -> bool {
        // A policy presses the same key frame after frame by design, and its own limits hold it.
        if matches!(act.action, Action::Wait { .. } | Action::ReleaseAll {}) || act.guard.is_some()
        {
            return false;
        }
        if self.tries.agent != act.agent {
            self.tries = Tries {
                agent: act.agent.clone(),
                list: Vec::new(),
            };
        }
        let mut round = self.tries.list.last().map_or(0, |last| last.round);
        let this = Try {
            action_id: act.action_id.clone(),
            round,
            action: act.action.clone(),
            control: self.control_of(act),
            basis: act.basis_frame,
            more: act.more,
            began_us: now,
            busy: self.busy_by_itself(now),
            changed: None,
        };
        let under_way = (self.tries.list.iter()).filter(|t| !self.over(&t.action_id));
        let under_way: Vec<&Try> = under_way.collect();
        // What was sent just before it and is still under way may change what it finds.
        let after_another = under_way.iter().any(|t| !self.one_target(t, &this));
        if under_way.is_empty() {
            round += 1;
        }
        let failed = |n: u64| {
            let of = || self.tries.list.iter().filter(|t| t.round == n);
            of().any(|t| self.one_target(t, &this)) && of().all(|t| self.no_effect_of(t))
        };
        let allowed = u64::from(self.settings.tries);
        if allowed > 0 && round > allowed && !after_another && (round - allowed..round).all(failed)
        {
            return true;
        }
        self.tries.list.retain(|t| t.round + allowed >= round);
        self.tries.list.push(Try { round, ..this });
        false
    }

    /// The core looked up what is different after an action.
    pub fn effect(&mut self, effect: &Effect) {
        let tries = &mut self.tries.list;
        if let Some(t) = tries.iter_mut().find(|t| t.action_id == effect.action_id) {
            t.changed = Some(effect.changed);
        }
    }

    /// Whether nothing more is to come of an action: it ended, and the screen came to rest after
    /// it.
    fn over(&self, action_id: &str) -> bool {
        self.known
            .get(action_id)
            .is_none_or(|known| known.receipt.status != ReceiptStatus::Queued)
            && !self
                .watches
                .iter()
                .any(|watch| watch.action_id == action_id)
    }

    /// The control under the act's point in its basis frame's table, when it alone there is of
    /// its kind and name.
    fn control_of(&self, act: &Act) -> Option<Element> {
        let at = *points(&act.action).first()?;
        let table = self.frame_note(act.basis_frame)?.elements.as_ref()?;
        let under = table.at(at)?;
        (under.name.is_some() && the_one(table, under).is_some()).then(|| under.clone())
    }

    /// Whether two tries are the same action at one target: the same control, wherever it is, or
    /// points close to each other.
    fn one_target(&self, a: &Try, b: &Try) -> bool {
        let (at_a, at_b) = (points(&a.action), points(&b.action));
        let near = at_a
            .iter()
            .zip(&at_b)
            .all(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]) <= self.settings.same_target_px);
        let one_control = matches!((&a.control, &b.control), (Some(a), Some(b))
            if a.role == b.role && a.name == b.name);
        let same = match (&a.action, &b.action) {
            // Its beginning is all there is of it to go by.
            (Action::Type { text }, Action::Type { text: begun }) if b.more => {
                text.starts_with(begun)
            }
            (a, b) => anywhere(a) == anywhere(b),
        };
        same && (near || one_control)
    }

    /// Whether a try showed no effect: as the core said, else as the screen here shows, for
    /// what the core does not follow, a client's outside it. One with points: no change since its basis
    /// frame reached the pixels around them, the patch the stale check compares, or the newest
    /// frame's picture there is the basis frame's. A button's pressed look comes and goes, and a
    /// widget elsewhere ticks on; neither is the try's doing. Where the picture around a control
    /// moves by itself (a player's button over the video), the control decides: it is as it was,
    /// and the shell read back that nothing happened or nothing else on the screen changed. A
    /// try without a point, or whose basis frame is gone, is judged by the whole screen: no
    /// frame since it began changed beyond where the screen was changing by itself. A key of the
    /// computer's own has done what it does whatever the screen shows.
    fn no_effect_of(&self, t: &Try) -> bool {
        if to_computer(&t.action) {
            return false;
        }
        if let Some(changed) = t.changed {
            return !changed;
        }
        let still = || {
            !self.frames.iter().any(|frame| {
                frame.captured_us > t.began_us && changed_beyond(&frame.changed, &t.busy)
            })
        };
        let points = points(&t.action);
        let basis = self
            .frames
            .iter()
            .position(|frame| frame.frame_id == t.basis);
        let (Some(index), false) = (basis, points.is_empty()) else {
            return still();
        };
        let basis = &self.frames[index];
        let newest = self
            .frames
            .back()
            .expect("the history holds the basis frame");
        let as_it_was = t.control.as_ref().is_some_and(|control| {
            newest
                .elements
                .as_ref()
                .and_then(|table| the_one(table, control))
                .is_some_and(|now| now.value == control.value && now.enabled == control.enabled)
        });
        let read_back = || {
            self.known
                .get(&t.action_id)
                .is_some_and(|known| known.receipt.reason == Some(Reason::NoEffect))
        };
        if as_it_was && (read_back() || still()) {
            return true;
        }
        let image = basis.geometry.image.map(|side| side as usize);
        // Read at most once, and only when a change reached a point.
        let mut read = None;
        points.into_iter().all(|point| {
            let [x, y, w, h] = patch(image, point).map(|side| side as f64);
            let area = Rect { x, y, w, h };
            if !self
                .frames
                .range(index + 1..)
                .any(|later| reaches(later, basis, &area, &[]))
            {
                return true;
            }
            read.get_or_insert_with(|| self.pictures(basis, newest))
                .as_ref()
                .is_some_and(|(before, after)| changed_around(before, after, point).is_none())
        })
    }

    /// Where the screen was changing by itself before `at_us`: in the second before it or, when
    /// one of our own actions was changing the screen then, in the second before the first of
    /// those actions began, as what changed after that may be its doing.
    fn busy_by_itself(&self, at_us: Micros) -> Vec<Rect> {
        let ours_from = self
            .spans
            .iter()
            .copied()
            .chain(
                self.watches
                    .iter()
                    .map(|watch| (watch.start_us, Micros::MAX)),
            )
            .filter(|&(start_us, end_us)| {
                start_us < at_us && at_us.saturating_sub(BUSY_BEFORE_US) <= end_us
            })
            .map(|(start_us, _)| start_us)
            .min();
        self.busy_before(ours_from.unwrap_or(at_us))
    }

    /// Where the screen was changing by itself in the second before `at_us`: the changes of
    /// frames captured then, less those of frames captured while one of our own actions was
    /// changing it.
    fn busy_before(&self, at_us: Micros) -> Vec<Rect> {
        let ours = |at_us: Micros| {
            self.spans
                .iter()
                .any(|&(start_us, end_us)| start_us <= at_us && at_us <= end_us)
                || self.watches.iter().any(|watch| watch.start_us <= at_us)
        };
        self.frames
            .iter()
            .filter(|frame| {
                at_us.saturating_sub(BUSY_BEFORE_US) <= frame.captured_us
                    && frame.captured_us < at_us
                    && !ours(frame.captured_us)
            })
            .flat_map(|frame| match &frame.changed {
                Changed::Rects { rects } => rects.clone(),
                // A frame that changed everywhere says nothing about where.
                Changed::Everything {} | Changed::Nothing {} => Vec::new(),
            })
            .collect()
    }

    /// The core takes actions back: those waiting are cancelled, the one at the executor is
    /// aborted. A cancelled reply's later actions are cancelled as they arrive.
    pub fn cancel(&mut self, cancel: Cancel, now: Micros) -> Vec<Output> {
        let mut out = Vec::new();
        if let CancelTarget::Reply { reply_id } = &cancel.target {
            self.end_reply(reply_id, Reason::CancelledByCore);
        }
        let hit = |act: &Act| match &cancel.target {
            CancelTarget::Actions { action_ids } => action_ids.contains(&act.action_id),
            CancelTarget::Reply { reply_id } => act.reply_id.as_ref() == Some(reply_id),
        };

        if let Some(posting) = &mut self.posting
            && posting.abort.is_none()
            && hit(&self.known[&posting.action_id].act)
        {
            posting.abort = Some(Reason::CancelledByCore);
            out.push(Output::Abort {
                action_id: posting.action_id.clone(),
            });
        }
        for action_id in self.unqueue(hit, now, &mut out) {
            self.receipt(
                &action_id,
                ReceiptStatus::Cancelled,
                Some(Reason::CancelledByCore),
                None,
                &mut out,
            );
        }
        self.turn(now, &mut out);
        out
    }

    /// The right to act goes to `to` under a new epoch. In this order: the action at the
    /// executor is aborted, the queue is emptied, what is held is let go, the core is told.
    fn change_holder(
        &mut self,
        to: Party,
        reason: HolderReason,
        request_id: Option<u64>,
        void: Reason,
        now: Micros,
        out: &mut Vec<Output>,
    ) {
        self.hold = false;
        self.last_open = None;
        self.sure = None;
        let mut dropped = Vec::new();
        if let Some(posting) = &mut self.posting
            && posting.abort.is_none()
        {
            posting.abort = Some(void);
            out.push(Output::Abort {
                action_id: posting.action_id.clone(),
            });
            dropped.push(posting.action_id.clone());
        }
        let queued = self.unqueue(|_| true, now, out);
        dropped.extend(queued.iter().cloned());
        let released = mem::take(&mut self.held);
        if !released.is_empty() {
            out.push(Output::Release {
                keys: released.clone(),
            });
        }

        self.epoch += 1;
        self.holder = to;
        self.reason = reason;
        self.since_us = now;
        // The screen may be another now.
        self.no_effect = None;
        self.pointer_wait = None;
        out.push(Output::Send(ShellMessage::Holder(Holder {
            request_id,
            released,
            dropped,
            ..self.holder()
        })));
        for action_id in queued {
            self.receipt(&action_id, ReceiptStatus::Dropped, Some(void), None, out);
        }
    }

    /// Takes the matching actions out of the queue. When the first one goes while the user is
    /// being asked about it, the question is taken back.
    fn unqueue(
        &mut self,
        matches: impl Fn(&Act) -> bool,
        now: Micros,
        out: &mut Vec<Output>,
    ) -> VecDeque<String> {
        let first = self.queue.front().cloned();
        let (gone, kept): (VecDeque<String>, VecDeque<String>) = mem::take(&mut self.queue)
            .into_iter()
            .partition(|action_id| matches(&self.known[action_id].act));
        self.queue = kept;
        if let Some(first) = first
            && gone.front() == Some(&first)
            && let Asked::Shown(by, question, front) = mem::replace(&mut self.asked, Asked::No)
        {
            let text = question.text.clone();
            self.not_agreed(&first, Asked::Shown(by, question, front), None);
            out.push(Output::HideConfirm {
                action_id: first.clone(),
            });
            out.push(confirmation(
                &first,
                ConfirmationState::Withdrawn,
                by,
                text,
                now,
            ));
        }
        gone
    }

    /// A rejection or an interruption ends the action's reply: what is queued of it is
    /// dropped, and so is what arrives later, with `reason`.
    fn drop_reply(
        &mut self,
        reply_id: Option<String>,
        reason: Reason,
        now: Micros,
        out: &mut Vec<Output>,
    ) {
        let Some(reply_id) = reply_id else {
            return;
        };
        self.end_reply(&reply_id, reason);
        for action_id in self.unqueue(|act| act.reply_id.as_ref() == Some(&reply_id), now, out) {
            let status = match reason {
                Reason::CancelledByCore => ReceiptStatus::Cancelled,
                _ => ReceiptStatus::Dropped,
            };
            self.receipt(&action_id, status, Some(reason), None, out);
        }
    }

    /// Remembers that the reply ended early, and with which reason its later actions are
    /// answered. The first end stands.
    fn end_reply(&mut self, reply_id: &str, reason: Reason) {
        if self
            .ended_replies
            .iter()
            .all(|(ended, _, _)| ended != reply_id)
        {
            self.ended_replies
                .push_back((reply_id.to_owned(), reason, self.epoch));
            // An action of an earlier epoch is refused whatever its reply, so those replies can
            // be forgotten; one of the current epoch cannot.
            while self.ended_replies.len() > REMEMBERED_REPLIES
                && self
                    .ended_replies
                    .front()
                    .is_some_and(|(_, _, epoch)| *epoch != self.epoch)
            {
                self.ended_replies.pop_front();
            }
        }
    }

    /// Sends the action's receipt with a new status and keeps it for resends. Any status but
    /// `Queued` is the action's last.
    fn receipt(
        &mut self,
        action_id: &str,
        status: ReceiptStatus,
        reason: Option<Reason>,
        detail: Option<String>,
        out: &mut Vec<Output>,
    ) {
        let known = self
            .known
            .get_mut(action_id)
            .expect("an action is recorded when it arrives, before its first receipt");
        let receipt = &mut known.receipt;
        receipt.status = status;
        receipt.reason = reason;
        receipt.detail = detail.or_else(|| known.again.clone());
        receipt.held = self.held.clone();
        out.push(Output::Send(ShellMessage::Receipt(receipt.clone())));

        if status != ReceiptStatus::Queued {
            self.ended.push_back(action_id.to_owned());
            // An act of an earlier epoch is refused whether or not its id is remembered, so
            // those can be forgotten. One of the current epoch is kept: forgotten, it would run
            // again when sent again.
            while self.ended.len() > REMEMBERED_ACTIONS
                && let Some(oldest) = self.ended.front()
                && self.known[oldest].act.epoch != self.epoch
            {
                self.known.remove(oldest);
                self.ended.pop_front();
            }
        }
    }

    /// What can happen because time passed or something ended: a screen came to rest, or the
    /// next action's turn came.
    fn turn(&mut self, now: Micros, out: &mut Vec<Output>) {
        // Let go of meanwhile: by a new holder, or for the user's talking.
        if self.held.is_empty() {
            self.policy_held.clear();
        }
        // Under an action at the executor too: begun just before the limit, it would keep
        // what was down before it down for as long as it takes. It is stopped there, and what
        // it leaves down itself is seen when it reports.
        let hold_us = Micros::from(self.settings.policy_hold_ms) * 1000;
        if (self.policy_held.iter()).any(|(_, since)| now >= since + hold_us) {
            self.policy_held.clear();
            if let Some(posting) = &mut self.posting
                && posting.abort.is_none()
            {
                posting.let_go = true;
                out.push(Output::Abort {
                    action_id: posting.action_id.clone(),
                });
            }
            out.push(Output::Release {
                keys: mem::take(&mut self.held),
            });
        }
        let quiet_us = Micros::from(self.settle.quiet_ms) * 1000;
        let timeout_us = Micros::from(self.settle.timeout_ms) * 1000;
        let no_change_us = Micros::from(self.settle.no_change_ms) * 1000;
        let rest_us = Micros::from(self.settings.user_quiet_ms) * 1000;
        let mut spans = Vec::new();
        let mut unchanged = Vec::new();
        self.watches.retain(|watch| {
            let deadline_us = watch.end_us + timeout_us;
            let quiet_since_us = watch.end_us + no_change_us;
            let (settled_us, frame_id, no_change) = match watch.last_change {
                // At rest: the screen is as the last changed frame shows it.
                Some((at_us, frame_id)) if at_us + quiet_us <= now.min(deadline_us) => {
                    (at_us, Some(frame_id), false)
                }
                // Not when the wait runs out first: then nothing was seen for all of it.
                None if now >= quiet_since_us && quiet_since_us <= deadline_us => {
                    (quiet_since_us, None, true)
                }
                _ if now >= deadline_us => (deadline_us, None, false),
                _ => return true,
            };
            out.push(Output::Send(ShellMessage::Settled(Settled {
                action_id: watch.action_id.clone(),
                first_change_us: watch.first_change_us,
                settled_us,
                frame_id,
                timed_out: frame_id.is_none() && !no_change,
                no_change,
            })));
            spans.push((watch.start_us, settled_us));
            if no_change {
                unchanged.push(watch.action_id.clone());
            }
            false
        });
        for span in spans {
            self.spans.push_back(span);
            if self.spans.len() > REMEMBERED_APPLIED {
                self.spans.pop_front();
            }
        }
        // Done in the background, and the screen did not change: it showed no effect.
        for action_id in unchanged {
            if let Some(known) = self.known.get(&action_id)
                && known.act.epoch == self.epoch
                && matches!(&known.receipt.way, Some(way) if way.by == Means::Accessibility)
            {
                self.no_effect = Some(known.act.action.clone());
            }
        }

        if let Some(posting) = &mut self.posting
            && let Some(typed) = &mut posting.typed
            && posting.abort.is_none()
            && !self.hold
            && let Act { action, more, .. } = &self.known[&posting.action_id].act
            && let Action::Type { text } = action
            && (*typed < text.len() || !more)
        {
            out.push(Output::TypeMore(TypeMore {
                action_id: posting.action_id.clone(),
                text: text[*typed..].to_owned(),
                last: !more,
            }));
            posting.typed = more.then_some(text.len());
        }

        while self.posting.is_none()
            && !matches!(self.asked, Asked::Shown(..))
            && self.talk != Talk::Talking
            && !self.hold
        {
            let Some(action_id) = self.queue.front().cloned() else {
                break;
            };
            if self
                .last_start_us
                .is_some_and(|start_us| now < start_us + self.gap_us)
            {
                break;
            }
            // Held back for the pointer: it waits for the user's to rest, or gives up.
            if let Some(wait) = &self.pointer_wait
                && wait.action_id == action_id
                && self
                    .last_pointer_us
                    .is_some_and(|at_us| now < at_us + rest_us)
            {
                if now < wait.since_us + POINTER_WAIT_US {
                    break;
                }
                let why = self.pointer_wait.take().expect("seen above").why;
                let reply_id = self.known[&action_id].act.reply_id.clone();
                self.asked = Asked::No;
                self.queue.pop_front();
                self.receipt(
                    &action_id,
                    ReceiptStatus::Rejected,
                    Some(Reason::UserUsingMouse),
                    Some(why),
                    out,
                );
                self.drop_reply(reply_id, Reason::PriorRejected, now, out);
                continue;
            }
            let known = &self.known[&action_id];
            // Where it goes shows once the screen is at rest after the open.
            let after_open = known.after_open.clone();
            let to_computer = to_computer(&known.act.action);
            if after_open.as_ref().is_some_and(|open| !self.over(open)) {
                break;
            }
            if self.leaves_unseen(&known.act, now) {
                break;
            }
            if self.dark && self.waits_for_a_picture(&known.act, now) {
                break;
            }
            let newest = self.frames.back().map(|frame| frame.frame_id);
            let seen_changed = self
                .looks_changed
                .as_ref()
                .is_some_and(|(id, frame)| *id == action_id && Some(*frame) == newest);
            // Looked at once a frame: each look reads two pictures.
            if seen_changed && self.too_early(&known.act, now) {
                break;
            }
            let verdict = self.check(&known.act, after_open.as_deref(), now, known.asked_us, None);
            if matches!(verdict, Err((Reason::StaleTarget, _))) && self.too_early(&known.act, now) {
                self.looks_changed = newest.map(|frame| (action_id, frame));
                break;
            }
            if let (Ok(_), Some(open), false) = (&verdict, &after_open, to_computer) {
                let window = self.frames.back().and_then(window);
                let open = self.known.get_mut(open).expect("the open is known");
                open.typed_in = open.typed_in.or(window);
            }
            let down_already = self.down_already(&self.known[&action_id].act);
            // A yes is to what they saw.
            if verdict.is_ok()
                && matches!(self.asked, Asked::Yes)
                && self.is_not_as_seen(&action_id)
            {
                self.asked = Asked::No;
                self.answered_yes = None;
                // The shell looks at what is there now, for the one question that is put in its place.
                if self.judges {
                    let known = self.known.get_mut(&action_id);
                    known.expect("a queued action is known").judged = false;
                }
            }
            // With the user's yes to it, or theirs in advance, it goes.
            let (mut refused, mut asks_again) = (None, None);
            if let (Ok(_), Asked::No) = (&verdict, &self.asked) {
                let mut unagreed = self.unagreed_to(&action_id);
                if unagreed.any(|(_, meets)| meets == Meets::Perhaps) {
                    break;
                }
                refused = self.refuses(&action_id);
                let first = self.unagreed_to(&action_id).next();
                let control = self.control(&self.known[&action_id].act);
                asks_again =
                    first.map(|(one, meets)| one.again(meets, control.as_ref(), self.platform));
            }
            if refused.is_some() {
                self.was_no_try(&action_id);
            }
            let verdict = refused.map_or(verdict, |why| Err((Reason::NotAgreed, why)));
            let sure = self.is_sure(&action_id);
            let known = self
                .known
                .get_mut(&action_id)
                .expect("a queued action is known");
            known.receipt.times.checked_us = Some(now);
            // A question of the shell's own that does not fit any more.
            let asked_before = match self.judges && !known.judged {
                true => self.shell_asks.take_if(|(held, _)| *held == action_id),
                false => None,
            };
            let asked_before = asked_before.map(|(_, confirm)| confirm);
            if verdict.is_ok() && down_already {
                self.queue.pop_front();
                self.receipt(&action_id, ReceiptStatus::Applied, None, None, out);
                out.push(Output::Send(ShellMessage::Settled(Settled {
                    action_id,
                    first_change_us: None,
                    settled_us: now,
                    frame_id: self.frames.back().map(|frame| frame.frame_id),
                    timed_out: false,
                    no_change: true,
                })));
                continue;
            }
            if self.judges
                && !known.judged
                && !self.settings.pre_authorized
                && matches!(self.asked, Asked::No)
                && let Ok(geometry) = &verdict
                && let Some(confirm) = (known.act.confirm.as_ref()).or(asked_before.as_ref())
            {
                // The shell goes by all of the text.
                if known.act.more {
                    break;
                }
                let (geometry, confirm) = (*geometry, confirm.clone());
                let act = &self.known[&action_id].act;
                let (pid, window) = self.meant_for(act);
                let slid = self.slid(act);
                out.push(Output::Judge {
                    action_id: action_id.clone(),
                    action: moved_by(&act.action, slid),
                    geometry,
                    pid,
                    window,
                    confirm,
                });
                self.queue.pop_front();
                self.posting = Some(Posting {
                    action_id,
                    epoch: self.epoch,
                    judged: true,
                    slid,
                    abort: None,
                    background: false,
                    pointer: false,
                    borrow: false,
                    stale: None,
                    yes: false,
                    let_go: false,
                    typed: None,
                });
                break;
            }
            // The shell's question, when it held the action back, stands for the model's: the
            // user's yes to the model's, if they gave one, was spent on the post it held back.
            let to_ask = self
                .shell_asks
                .as_ref()
                .filter(|(held, _)| *held == action_id)
                .map(|(_, confirm)| (Asker::Shell, confirm.clone()))
                .or_else(|| {
                    known
                        .act
                        .confirm
                        .clone()
                        .map(|confirm| (Asker::Model, confirm))
                })
                .or_else(|| Some((Asker::Shell, asks_again?)))
                .filter(|_| matches!(self.asked, Asked::No));
            let agreed = |confirm: &Confirm| {
                let does = confirm.about.as_ref().map(|about| about.does);
                self.settings.pre_authorized
                    || does.is_some_and(|does| self.for_task.contains(&does))
                    || sure
            };
            match (verdict, to_ask) {
                (Ok(_), Some((by, confirm))) if !agreed(&confirm) => {
                    let text = confirm.text.clone();
                    let about = confirm.about.clone();
                    let timeout_ms = Some(confirm.timeout_ms);
                    known.shown_us = Some(now);
                    let front = self.frames.back().and_then(|frame| frame.frontmost.clone());
                    self.asked = Asked::Shown(by, confirm.clone(), front);
                    self.saw = None;
                    out.push(Output::ShowConfirm {
                        action_id: action_id.clone(),
                        confirm,
                    });
                    out.push(Output::Send(ShellMessage::Confirmation(Confirmation {
                        action_id: action_id.clone(),
                        state: ConfirmationState::Shown,
                        by,
                        text,
                        at_us: now,
                        timeout_ms,
                        about,
                    })));
                }
                (Ok(geometry), to_ask) => {
                    let yes = matches!(self.asked, Asked::Yes) || to_ask.is_some();
                    let waited = self
                        .pointer_wait
                        .take_if(|wait| wait.action_id == action_id);
                    let (background, pointer) = match waited {
                        Some(wait) => (wait.background, true),
                        None if !self.settings.act_in_background => (false, true),
                        // A wait does nothing in the background or out of it.
                        None if matches!(known.act.action, Action::Wait { .. }) => (true, false),
                        // The same command again right after it showed no effect in the
                        // background: input events this time, once.
                        None => {
                            let again = self.no_effect.take().as_ref() == Some(&known.act.action);
                            (!again, false)
                        }
                    };
                    // The pointer is lent for a click only: a drag, a hold and a scroll keep it
                    // longer than a hand stays off the mouse. Not while a button of the agent's
                    // is down: a move would drag.
                    let borrow = self.settings.borrow_pointer
                        && self.settings.act_in_background
                        && !pointer
                        && matches!(known.act.action, Action::Click { at: Some(_), .. })
                        && !self.held.iter().any(|name| name.starts_with("mouse_"));
                    // A policy's action is not posted with what a model's action left down:
                    // a policy may press no cmd, and with a model's cmd still down its key
                    // would be pressed with it. What a policy holds down itself stays.
                    if known.act.guard.is_some()
                        && self.policy_held.is_empty()
                        && !self.held.is_empty()
                    {
                        out.push(Output::Release {
                            keys: mem::take(&mut self.held),
                        });
                    }
                    // Agreed to in advance: the executor hears the yes as it would after the user's.
                    if let Some((by, confirm)) = to_ask {
                        out.push(confirmation(
                            &action_id,
                            ConfirmationState::PreAuthorized,
                            by,
                            confirm.text.clone(),
                            now,
                        ));
                        out.push(Output::Allow {
                            action_id: action_id.clone(),
                            text: confirm.text.into(),
                        });
                    }
                    let known = &self.known[&action_id];
                    let (pid, window) = self.meant_for(&known.act);
                    let typed = match &known.act.action {
                        Action::Type { text } if known.act.more => Some(text.len()),
                        _ => None,
                    };
                    let slid = self.slid(&known.act);
                    let not_on = match yes {
                        true => Vec::new(),
                        false => self.not_on(&action_id),
                    };
                    out.push(Output::Post(Post {
                        action_id: action_id.clone(),
                        action: moved_by(&known.act.action, slid),
                        geometry,
                        background,
                        pointer,
                        borrow,
                        pid,
                        window,
                        more: typed.is_some(),
                        not_on,
                    }));
                    if yes {
                        self.agreed(&action_id);
                    }
                    if sure {
                        self.answers_with_it(&action_id);
                    }
                    // The user's yes, if there was one, is spent on this action.
                    self.asked = Asked::No;
                    self.queue.pop_front();
                    self.posting = Some(Posting {
                        action_id,
                        epoch: self.epoch,
                        judged: false,
                        slid,
                        abort: None,
                        background,
                        pointer,
                        borrow,
                        stale: None,
                        yes,
                        let_go: false,
                        typed,
                    });
                }
                (Err((reason, detail)), _) => {
                    let reply_id = known.act.reply_id.clone();
                    self.asked = Asked::No;
                    self.queue.pop_front();
                    self.receipt(
                        &action_id,
                        ReceiptStatus::Rejected,
                        Some(reason),
                        Some(detail),
                        out,
                    );
                    self.drop_reply(reply_id, Reason::PriorRejected, now, out);
                }
            }
        }
        self.notes_what_they_see();
    }

    /// What the window in front held by the newest frame, when that has its controls.
    fn sees(&self) -> Option<Saw> {
        use ElementRole::{ComboBox, PopUpButton, TextArea, TextField};
        let frame = self.frames.back()?;
        let table = frame.elements.as_ref()?;
        let fields = (table.items.iter())
            .filter(|item| matches!(item.role, TextField | TextArea | ComboBox | PopUpButton))
            .map(|item| (item.role, item.name.clone(), item.value.clone()));
        Some(Saw {
            window: window(frame)?,
            fields: fields.collect(),
            truncated: table.truncated,
        })
    }

    /// While the user is asked: what they see, once what was done before the question shows.
    fn notes_what_they_see(&mut self) {
        let shows = |(_, end_us): &(String, Micros)| {
            (self.frames.back()).is_some_and(|newest| *end_us < newest.captured_us)
        };
        if self.saw.is_none()
            && matches!(self.asked, Asked::Shown(..))
            && self.watches.is_empty()
            && self.applied.back().is_none_or(shows)
        {
            self.saw = self.sees();
        }
    }

    /// Whether a field of the window holds something else than when the user was asked, or is new there:
    /// another recipient or one more, other words, another amount. Not one that the shell's question told them itself:
    /// the shell looks at that again.
    fn is_not_as_seen(&self, action_id: &str) -> bool {
        let (Some(saw), Some(now)) = (&self.saw, self.sees()) else {
            return false;
        };
        let asks = self.shell_asks.as_ref();
        let about = asks.filter(|(held, _)| held == action_id);
        let about = about.and_then(|(_, confirm)| confirm.about.as_ref());
        let told = |value: &Option<String>| {
            value.is_some() && about.is_some_and(|about| [&about.to, &about.sends].contains(&value))
        };
        // Two of one kind and name are told apart by their order.
        let mut left = now.fields;
        let holds_another = |(role, name, value): &Field| {
            let same = left.iter().position(|(r, n, _)| (r, n) == (role, name));
            same.is_some_and(|at| left.remove(at).2 != *value) && !told(value)
        };
        let another = saw.fields.iter().any(holds_another);
        let new = !left.is_empty() && !saw.truncated && !now.truncated;
        saw.window == now.window && (another || new)
    }
}

/// The click so far from where it was to go.
fn moved_by(action: &Action, [right, down]: Point) -> Action {
    let mut action = action.clone();
    if let Action::Click { at: Some(at), .. } | Action::MouseDown { at: Some(at), .. } = &mut action
    {
        *at = [at[0] + right, at[1] + down];
    }
    action
}

/// The action wherever it is done.
fn anywhere(action: &Action) -> Action {
    let mut action = action.clone();
    match &mut action {
        Action::Click { at, .. }
        | Action::MouseDown { at, .. }
        | Action::MouseUp { at, .. }
        | Action::Scroll { at, .. } => {
            if let Some(at) = at {
                *at = [0.0, 0.0];
            }
        }
        Action::Move { to } => *to = [0.0, 0.0],
        Action::Drag { from, to, .. } => {
            if let Some(from) = from {
                *from = [0.0, 0.0];
            }
            *to = [0.0, 0.0];
        }
        _ => {}
    }
    action
}

/// The control of `table` of the kind and the name of `control`, when there is one alone.
fn the_one<'a>(table: &'a Elements, control: &Element) -> Option<&'a Element> {
    let mut same = table
        .items
        .iter()
        .filter(|e| e.role == control.role && e.name == control.name);
    let one = same.next()?;
    same.next().is_none().then_some(one)
}

/// What the core is told about a question to the user that is not being shown.
fn confirmation(
    action_id: &str,
    state: ConfirmationState,
    by: Asker,
    text: Wording,
    at_us: Micros,
) -> Output {
    Output::Send(ShellMessage::Confirmation(Confirmation {
        action_id: action_id.to_owned(),
        state,
        by,
        text,
        at_us,
        timeout_ms: None,
        about: None,
    }))
}
