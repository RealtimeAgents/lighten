//! The messages between a shell and the library, each declared here and nowhere else: what a shell
//! tells ([`ShellEvent`]) and what it is told ([`ShellCommand`]), one JSON object each.
//!
//! A message that says what one between the shell and the core says holds that struct of
//! [`ra_protocol`]; one with fields of its own says in what it differs. Both sides are closed: a
//! field the other does not know is an error.

use ra_protocol::{
    Action, Capture, Changed, Confirm, Displays, Elements, FrameId, FrameStages, Frontmost,
    Geometry, HotkeyName, KeyPhase, LiveAction, LiveDrop, LiveMic, LiveMuted, LiveStart, LiveState,
    LiveStop, LiveUsage, LiveWords, Locate, LocateFailed, Located, Micros, NotOn, Ocr, OcrFailed,
    OcrResult, PauseAnswered, Perceive, Persistent, Point, PolicyAnswered, Progress, Question,
    QuestionFolder, Rect, Show, Status, TypeMore, UserWords, Way, WindowElements, Zoom, ZoomFailed,
};
use ra_words::Wording;
use schemars::generate::SchemaSettings;
use schemars::{JsonSchema, Schema, schema_for};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// What happened on the machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "event", rename_all = "snake_case", deny_unknown_fields)]
pub enum ShellEvent {
    /// A frame was captured. Its JPEG is the event's block; a frame that shows no change may
    /// come without one.
    // The library adds the protocol's `last_action`, which the gate knows, and the encoding.
    Frame {
        frame_id: FrameId,
        captured_us: Micros,
        geometry: Geometry,
        changed: Changed,
        skipped: u32,
        #[serde(default)]
        frontmost: Option<Frontmost>,
        #[serde(default)]
        pointer: Option<Point>,
        #[serde(default)]
        elements: Option<Elements>,
        // Boxed: the variant is the event's largest by far.
        #[serde(default)]
        stages: Option<Box<FrameStages>>,
    },
    /// The controls of the window of frame `frame_id`, read on beside the frames where the
    /// frame's own read stopped short.
    Elements(WindowElements),
    Displays(Displays),
    /// Where the window in front is, in global points. Sent before the first frame it is so on and
    /// each time it is another place, by a shell with more than one display; with no window in front
    /// the last one stands. The library tells which display that is ([`ra_protocol::display_of`]).
    // The protocol's names that display.
    Front {
        rect: Rect,
    },
    /// The user touched the mouse or the keyboard. While a confirmation is shown, the shell
    /// leaves out the input that answers it (a click on its buttons, its keys).
    UserInput {
        kind: InputKind,
    },
    /// The user pressed Escape twice.
    EscapeTwice {},
    /// A global hot key. `stop` down stops; `start` down lets agents act again after a stop.
    // The library adds the time.
    Hotkey {
        key: HotkeyName,
        phase: KeyPhase,
    },
    /// The stop button on the screen.
    StopButton {},
    ConfirmAnswered {
        action_id: String,
        answer: AnswerName,
    },
    /// Nothing is answered with it: the question comes again, as a new [`ShellCommand::ShowQuestion`].
    QuestionFolder(QuestionFolder),
    /// The user pressed Continue or End on the card of a paused task. The shell leaves the click
    /// itself out of [`ShellEvent::UserInput`].
    PauseAnswered(PauseAnswered),
    /// The user pressed a button of a question about a policy on the card. The shell leaves the click
    /// itself out of [`ShellEvent::UserInput`].
    PolicyAnswered(PolicyAnswered),
    /// The executor held back the action it was handed, before its first event: what it lands
    /// on needs the user's word by the shell's own rule. The gate asks with `confirm`, or, when
    /// the session is pre-authorized, answers yes at once ([`ShellCommand::Allow`]).
    NeedsConfirm {
        confirm: Confirm,
        /// The message the action is about to send, as far as actions typed it. When the same one
        /// went out there shortly before, the gate puts that to the question
        /// ([`ra_gate::Gate::needs_confirm_to_send`]); a yes covers the longer question too.
        #[serde(default)]
        sends: Option<String>,
    },
    /// The executor held back the action it was handed, before its first event: it needs the
    /// real pointer, which the post did not give it; `why` says what needs it. The gate hands it
    /// over again once the user's pointer rests, or refuses it ([`ra_gate::Gate::needs_pointer`]).
    NeedsPointer {
        why: String,
    },
    /// The executor has taken the borrowed pointer to the target of the click it was handed
    /// ([`ShellCommand::Post`] with `borrow`) and has pressed nothing yet; `moved_us` is when it
    /// posted the move. The gate checks the click once more and answers with
    /// [`ShellCommand::Press`] or [`ShellCommand::Abort`] ([`ra_gate::Gate::arrived`]).
    Arrived {
        moved_us: Micros,
    },
    /// The executor finished with the action it was handed.
    Posted {
        start_us: Micros,
        end_us: Micros,
        outcome: OutcomeName,
        /// With every outcome but `done`; with `interrupted` only when the shell stopped a text
        /// by itself, as the keyboard's focus is not where the text before it went.
        #[serde(default)]
        detail: Option<String>,
        /// With `interrupted`.
        #[serde(default)]
        progress: Option<Progress>,
        held: Vec<String>,
        /// How it was carried out; absent when nothing was done (an action that could not be
        /// planned).
        #[serde(default)]
        way: Option<Way>,
    },
    /// The user submitted text.
    // The library numbers it. Which task it is for no shell says.
    UserText {
        text: String,
    },
    /// The talk key went down and the shell listens: nothing new is posted until
    /// [`ShellEvent::UtteranceEnded`], and the core is told ([`ra_protocol::UserSpeech`]). Sent
    /// once for each utterance that begins.
    UtteranceStarted {},
    /// The words heard so far of the utterance under way, all of them each time, from a speech
    /// engine that has words before the end. They reach the core only when its configuration has it
    /// guess at them (`speculate`); otherwise they are dropped here, and the session's records do not
    /// keep them.
    UserWords(UserWords),
    /// What the user said with the talk key is known: its text, or none when nothing came of it
    /// (nothing was heard, Escape, the engine failed). Sent once after each
    /// [`ShellEvent::UtteranceStarted`]. The text reaches the core as the user's words unless
    /// the user stopped, took over or typed something since the talk key went down.
    UtteranceEnded {
        #[serde(default)]
        text: Option<String>,
    },
    Status(Status),
    /// A line an MCP client wrote on its connection: one JSON-RPC message, without its line end.
    /// Its answers come as [`ShellCommand::McpReply`].
    McpLine {
        connection: u64,
        line: String,
    },
    /// The MCP client of this connection is gone.
    McpClosed {
        connection: u64,
    },
    /// The user turned Live on; the answers come as [`ShellCommand::LiveState`]. With `text_only`
    /// nothing is taken from the microphone: only words typed for the user (the MCP tool `live_say`)
    /// reach Live. With `goes_on` the talk of the session before this one goes on. With `by_client`
    /// it is on for a client's [`ShellCommand::LiveSwitch`], which said so.
    LiveStart(LiveStart),
    /// The user turned Live off.
    LiveStop(LiveStop),
    /// The user muted Live's microphone, or unmuted it.
    LiveMuted(LiveMuted),
    /// The user turned Persistent on or off. The session goes on, and Live with it.
    Persistent(Persistent),
    /// Whether what a client says is typed into a terminal, and a yes given at a client, count as
    /// the user's own word: as the user set it in the app, when the session starts and at each
    /// change. Until it is said they do not.
    TerminalAnswers {
        on: bool,
    },
    /// A piece of the microphone's sound while Live is on, silence too: 20 to 40 ms of 16-bit
    /// little-endian samples as the event's block. Live takes 16 kHz mono.
    LiveMic(LiveMic),
    /// The shell's own voice detection: the user started or stopped speaking.
    // The library adds the time.
    LiveSpeech {
        speaking: bool,
    },
    /// While Live is on: what the app's own speech engine, on this machine, wrote down of a
    /// short utterance from the microphone Live holds. A stop word stops the task under way without
    /// waiting for the model.
    // The library adds the time.
    LiveHeard {
        text: String,
    },
    /// The text read for a [`ShellCommand::Ocr`].
    OcrResult(OcrResult),
    /// A [`ShellCommand::Ocr`] was not read: the frame is no longer held, or the system failed.
    OcrFailed(OcrFailed),
    /// The close-up a [`ShellCommand::Zoom`] asked for, as the event's block: a JPEG of `image`
    /// pixels.
    // The library adds the encoding.
    ZoomResult {
        request_id: u64,
        image: [u32; 2],
    },
    /// A [`ShellCommand::Zoom`] came to nothing, and why in plain words.
    ZoomFailed(ZoomFailed),
    /// What a [`ShellCommand::Locate`] found: for a point, the control there, if any; for a name,
    /// the controls of the window that bear it. Rectangles in the image pixels of the request's
    /// frame.
    Located(Located),
    /// A [`ShellCommand::Locate`] was not answered, and why in plain words.
    LocateFailed(LocateFailed),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InputKind {
    /// The pointer moved with no button down.
    PointerMove,
    /// A key.
    Key,
    /// A key while the app's own box is open, which has the keyboard then.
    OwnBox,
    /// A button, a scroll or a drag.
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AnswerName {
    Yes,
    /// Yes, and to all of its kind until the next task ([`ra_gate::Answer::YesForTask`]).
    YesForTask,
    No,
    TimedOut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeName {
    Done,
    Failed,
    Interrupted,
    /// The shell would not carry it out ([`ra_gate::Outcome::Refused`]).
    Refused,
    /// It would have landed in an app the user keeps out of the picture or does not allow acting
    /// in: nothing was done.
    NotAllowed,
    /// The key would have pressed a control of the post's `not_on`; `detail` is its `why`.
    NotAgreed,
    /// Another app's window is over its target now, or another window has the keyboard than the
    /// one it is meant for ([`ShellCommand::Post`]): nothing was done.
    Stale,
    /// Done on the control itself, and what the shell read back says nothing happened
    /// ([`ra_gate::Outcome::NoEffect`]).
    NoEffect,
}

/// What the shell does next. Commands arrive one at a time, in the order to carry them out.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum ShellCommand {
    /// Capture this way from now on.
    // The rest of the protocol's is for the gate.
    Configure {
        capture: Capture,
    },
    /// Hand this action to the executor now; report with [`ShellEvent::Posted`] when it ends.
    /// Its points are in the image pixels of `geometry`. With `background`, do it without input
    /// events where the shell can, on the control itself; without `pointer`, the real pointer
    /// must not be used: an action that needs it is held back with [`ShellEvent::NeedsPointer`].
    /// With `borrow`, written only when it is true, a click that needs the real pointer is not
    /// held back: the shell takes the pointer to the target, reports [`ShellEvent::Arrived`],
    /// presses on [`ShellCommand::Press`] and puts the pointer back where the user's hand has it
    /// by then. `pid` and, for keys and text, `window` say which app and window it is meant for,
    /// when that is known: where another one is there, the shell does nothing
    /// ([`OutcomeName::Stale`]). With `more`, written only when it is true, the action is a text
    /// that is still being written: the rest follows with [`ShellCommand::TypeMore`], and the
    /// shell reports when it has typed the last of it. A Space in it, or that it is, is not pressed
    /// while a control of `not_on` has the keyboard ([`OutcomeName::NotAgreed`]).
    Post {
        action_id: String,
        action: Action,
        geometry: Geometry,
        background: bool,
        pointer: bool,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        borrow: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        pid: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        window: Option<u32>,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        more: bool,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        not_on: Vec<NotOn>,
    },
    /// Only for a shell that can ([`ra_protocol::Capability::Judge`]). The model asks `confirm` before
    /// this action: say what the shell would ask about it, and do nothing of it. Answer with
    /// [`ShellEvent::NeedsConfirm`]: the shell's own question where it has one, else `confirm` as it is.
    /// Where the action cannot be done, say so with [`ShellEvent::Posted`], as for a `post`.
    #[schemars(transform = with_words)]
    Judge {
        action_id: String,
        action: Action,
        geometry: Geometry,
        #[serde(skip_serializing_if = "Option::is_none")]
        pid: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        window: Option<u32>,
        confirm: Confirm,
    },
    /// What follows of the text of the action at the executor, right after what it has; `last`
    /// when the text ends there. The keyboard's focus must be where the text before it went:
    /// where it moved by anything but that text, the shell types no more and reports the action
    /// interrupted.
    TypeMore(TypeMore),
    /// The borrowed click whose pointer has arrived still passes the checks: press now.
    Press {
        action_id: String,
    },
    /// Ask the user; answer with [`ShellEvent::ConfirmAnswered`].
    #[schemars(transform = with_words)]
    ShowConfirm {
        action_id: String,
        confirm: Confirm,
    },
    /// The session is pre-authorized: take the question about this action as answered yes, as
    /// if the user had said yes to `text`, without showing it. Its `post` follows.
    Allow {
        action_id: String,
        text: String,
    },
    HideConfirm {
        action_id: String,
    },
    /// The user has answered this question somewhere else, in a terminal that follows the task:
    /// it goes off the screen, and whatever is answered to it there after all counts for nothing.
    /// `yes` stands for the user's word as one given on the screen does; the action it was about
    /// follows.
    EndConfirm {
        action_id: String,
        yes: bool,
    },
    /// Ask the user about something that is no action: what a command-line agent is to do.
    /// It is shown as a `show_confirm` is, but no `post` follows a yes. The answer is a [`ShellEvent::ConfirmAnswered`] with `question_id` as its
    /// `action_id`, and so is the [`ShellCommand::HideConfirm`] that takes it back.
    #[schemars(transform = with_words)]
    ShowQuestion(Question),
    /// Stop the action at the executor before its next event. The executor still reports it.
    Abort {
        action_id: String,
    },
    /// Let go of these keys and mouse buttons, and of what else an action has left down.
    Release {
        keys: Vec<String>,
    },
    Show {
        show: Show,
    },
    /// The session is over; with an error when it did not end by being stopped.
    Ended {
        error: Option<Wording>,
    },
    /// Write this line, and a line end, to the MCP client of this connection.
    McpReply {
        connection: u64,
        line: String,
    },
    /// The MCP client of this name holds the right to act, so the user can see who acts; `None`
    /// once no client does.
    Driver {
        name: Option<String>,
    },
    /// A step of a task, for the user to follow: the core's [`ra_core::Progress`], one command
    /// each, in the order the core sent them. A shell passes it on to the page that shows it: here it
    /// may be any object.
    Progress {
        #[schemars(with = "Map<String, Value>")]
        progress: ra_core::Progress,
    },
    /// How the session stands, at its beginning and whenever something of it changes: what the
    /// shell shows of the switches and of who works, and whether it may begin another session.
    /// Told again as it was, it says that a switch could not be turned on. It goes on to the pages as
    /// `progress` does, and may be any object too.
    Standing {
        #[schemars(with = "Map<String, Value>")]
        standing: ra_core::Standing,
    },
    /// Capture and read the screen this way from now on.
    Perceive(Perceive),
    /// Read the text in these rectangles of a frame, in its image pixels; answer with
    /// [`ShellEvent::OcrResult`] or [`ShellEvent::OcrFailed`].
    Ocr(Ocr),
    /// Capture `rect`, in the image pixels of the frame `frame_id`, anew at the display's own
    /// pixels, scaled down to fit `max_image`; answer with [`ShellEvent::ZoomResult`] or
    /// [`ShellEvent::ZoomFailed`].
    Zoom(Zoom),
    /// Look a control up in the accessibility data now, beyond the frame's table: the control at
    /// a point, or those of a window that bear a name; answer with [`ShellEvent::Located`] or
    /// [`ShellEvent::LocateFailed`]. Points are in the image pixels of the frame `frame_id`.
    Locate(Locate),
    /// How Live stands, on every change; `reason` is for the user.
    LiveState(LiveState),
    /// A piece of the model's voice to play after what is queued: 16-bit little-endian samples
    /// as base64 in `pcm`, since a command is JSON only.
    // The protocol's has them as its block.
    LiveAudio {
        rate: u32,
        channels: u8,
        pcm: String,
    },
    /// Stop playing now and throw away the voice that is queued. A `live_audio` after it is to
    /// be played.
    LiveDrop(LiveDrop),
    /// Words said in Live; the pieces of one utterance share an `id` and add up.
    LiveWords(LiveWords),
    /// What Live has used since it was turned on.
    LiveUsage(LiveUsage),
    /// What became of a command of Live's, for the user to see: `applied` when it ran, else the
    /// gate's `reason` or the core's own `detail` in words.
    LiveAction(LiveAction),
    /// An MCP client asks Live on or off (the tool `live`): what Live's menu item does, its
    /// consent asked as there. On, without `microphone` Live takes nothing from it
    /// ([`ShellEvent::LiveStart`] `text_only`), and without `speaker` its voice is not played.
    LiveSwitch {
        on: bool,
        microphone: bool,
        speaker: bool,
        /// Whether that is not the user's own word ([`ShellEvent::LiveStart`] `by_client`).
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        by_client: bool,
    },
}

/// Beside a question the C functions give the words it is made of ([`ShellCommand::json`]).
fn with_words(command: &mut Schema) {
    let fields = command.ensure_object().get_mut("properties");
    let fields = fields
        .and_then(Value::as_object_mut)
        .expect("a question has fields");
    let words = json!({
        "$ref": "#/$defs/Wording",
        "description": "What the question's text is made of, to say it in the user's language."
    });
    fields.insert("words".into(), words);
}

impl ShellCommand {
    /// As a shell in another language reads it. A question is known by its text (`allow`), whatever
    /// language it is read in: the shell gets the words beside it, as `words`, and shows them in the
    /// user's language while it stands.
    pub fn json(self) -> Vec<u8> {
        let json = match &self {
            Self::Judge { confirm, .. }
            | Self::ShowConfirm { confirm, .. }
            | Self::ShowQuestion(Question { confirm, .. }) => {
                let mut json = serde_json::to_value(&self).expect("a command is plain JSON");
                json["words"] = confirm.text.by_key();
                serde_json::to_vec(&json)
            }
            _ => serde_json::to_vec(&self.shown()),
        };
        json.expect("a command is plain JSON")
    }

    /// With what is words of ours as the user reads them. A question keeps its own.
    fn shown(self) -> Self {
        let shown = |said: Option<Wording>| said.map(|said| said.shown().into());
        match self {
            Self::Show { mut show } => {
                if let Some(text) = &mut show.text {
                    text.text = text.text.shown().into();
                }
                Self::Show { show }
            }
            Self::Ended { error } => Self::Ended {
                error: shown(error),
            },
            Self::Progress { progress } => Self::Progress {
                progress: progress.shown(),
            },
            Self::Standing { standing } => Self::Standing {
                standing: standing.shown(),
            },
            Self::LiveState(live) => Self::LiveState(LiveState {
                reason: shown(live.reason),
                ..live
            }),
            Self::LiveAction(action) => Self::LiveAction(LiveAction {
                detail: shown(action.detail),
                ..action
            }),
            other => other,
        }
    }
}

/// The JSON Schema of what a shell writes and of what it reads.
pub fn schema() -> Value {
    let written = SchemaSettings::default().for_serialize();
    json!({
        "shell_events": schema_for!(ShellEvent),
        "shell_commands": written.into_generator().into_root_schema_for::<ShellCommand>(),
    })
}
