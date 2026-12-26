//! The messages a shell and the core exchange.
//!
//! A shell is the part that touches one machine: it captures the screen, posts mouse and keyboard
//! events, draws on the screen and enforces the action gate. The core runs the agents. Both are in
//! one process: a message is handed over as it is and, for frames and audio, a block of bytes beside it.
//!
//! Every struct is closed: an unknown field is an error. A field a message does not have is left
//! out, not sent as null. The tagged enums' variants without fields are written `Name {}`, not
//! `Name`: serde lets unknown fields through on a unit variant.

pub mod app_files;
pub mod keys;
pub mod mcp;
pub mod words;

use ra_words::Wording;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What [`Hello::protocol`] holds. A shell and a core of different versions do not start.
pub const PROTOCOL: &str = "shell/1";

/// Microseconds on the shell's monotonic clock, the one clock of a session.
pub type Micros = u64;
pub type FrameId = u64;
/// Counts changes of the right to act. An action names the epoch it was sent under.
pub type Epoch = u64;
/// A point in the pixels of an action's basis frame: x right, y down.
pub type Point = [f64; 2];

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn holds(&self, [x, y]: Point) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

// ---- shell to core ----

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", deny_unknown_fields)]
pub enum ShellMessage {
    #[serde(rename = "hello")]
    Hello(Hello),
    #[serde(rename = "displays")]
    Displays(Displays),
    #[serde(rename = "front")]
    Front(Front),
    #[serde(rename = "frame")]
    Frame(Frame),
    #[serde(rename = "elements")]
    Elements(WindowElements),
    #[serde(rename = "holder")]
    Holder(Holder),
    #[serde(rename = "refused")]
    Refused(Refused),
    #[serde(rename = "receipt")]
    Receipt(Receipt),
    #[serde(rename = "settled")]
    Settled(Settled),
    #[serde(rename = "confirmation")]
    Confirmation(Confirmation),
    #[serde(rename = "pause.answered")]
    PauseAnswered(PauseAnswered),
    #[serde(rename = "question.answered")]
    QuestionAnswered(QuestionAnswered),
    #[serde(rename = "question.folder")]
    QuestionFolder(QuestionFolder),
    #[serde(rename = "policy.answered")]
    PolicyAnswered(PolicyAnswered),
    #[serde(rename = "user.text")]
    UserText(UserText),
    #[serde(rename = "user.words")]
    UserWords(UserWords),
    #[serde(rename = "user.speech")]
    UserSpeech(UserSpeech),
    #[serde(rename = "user.audio")]
    UserAudio(UserAudio),
    #[serde(rename = "hotkey")]
    Hotkey(Hotkey),
    #[serde(rename = "status")]
    Status(Status),
    #[serde(rename = "ocr.result")]
    OcrResult(OcrResult),
    #[serde(rename = "ocr.failed")]
    OcrFailed(OcrFailed),
    #[serde(rename = "zoom.result")]
    ZoomResult(ZoomResult),
    #[serde(rename = "zoom.failed")]
    ZoomFailed(ZoomFailed),
    #[serde(rename = "located")]
    Located(Located),
    #[serde(rename = "locate.failed")]
    LocateFailed(LocateFailed),
    #[serde(rename = "live.start")]
    LiveStart(LiveStart),
    #[serde(rename = "live.stop")]
    LiveStop(LiveStop),
    #[serde(rename = "live.mic")]
    LiveMic(LiveMic),
    #[serde(rename = "live.speech")]
    LiveSpeech(LiveSpeech),
    #[serde(rename = "live.input")]
    LiveInput(LiveInput),
    #[serde(rename = "live.heard")]
    LiveHeard(LiveHeard),
    #[serde(rename = "live.muted")]
    LiveMuted(LiveMuted),
    #[serde(rename = "persistent")]
    Persistent(Persistent),
}

/// The shell's first message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Hello {
    pub protocol: String,
    pub platform: Platform,
    /// The shell's own version.
    pub shell: String,
    pub displays: Vec<Display>,
    pub layout: u64,
    pub capabilities: Vec<Capability>,
    pub permissions: Permissions,
    pub allowed_apps: AllowedApps,
    /// Every question before an action, the model's `confirm` and the shell's own alike, counts
    /// as a yes given in advance: none is shown, and each is reported as `pre_authorized`
    /// ([`Confirmation`]). For benchmark and test runs whose task already grants what it asks
    /// for; left out when off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pre_authorized: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    Macos,
    Windows,
    Linux,
    /// One web page in a browser of its own, with no desktop around it.
    Page,
    /// A scripted shell with no machine behind it, for tests and replays.
    Fake,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    Capture,
    Input,
    Overlay,
    Hotkeys,
    Microphone,
    /// It answers [`Locate`]: what control is at a point, and which controls of a window bear a
    /// name, beyond those a frame lists.
    Locate,
    /// It types a text that is still being written ([`Act::more`], [`TypeMore`]).
    TypeMore,
    /// It has rules of its own for what the user is asked about, and says before a question of the
    /// model's what it would ask itself: then that is the one question.
    Judge,
    /// It has the text of all of the page in front, also of what is scrolled out of sight: it
    /// answers an [`Ocr`] whose rectangle reaches beyond the frame's image.
    PageText,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Display {
    pub id: u32,
    /// The top-left corner in global points.
    pub origin: Point,
    /// Width and height in points.
    pub size: [f64; 2],
    /// Width and height in pixels.
    pub pixels: [u32; 2],
    pub main: bool,
    /// What the system calls it, no two alike: by this a configuration names one, as its `id` may
    /// be another once it is plugged in again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Which of the displays a window at `window`, in global points, is on: the one that shows most of
/// it.
pub fn display_of(window: &Rect, displays: &[Display]) -> Option<u32> {
    let area = |display: &Display| {
        let [x, y] = display.origin;
        let [w, h] = display.size;
        let across = (window.x + window.w).min(x + w) - window.x.max(x);
        let down = (window.y + window.h).min(y + h) - window.y.max(y);
        across.max(0.0) * down.max(0.0)
    };
    let shown = displays.iter().map(|display| (display.id, area(display)));
    let most = shown.filter(|(_, area)| *area > 0.0);
    most.max_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(id, _)| id)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Permissions {
    pub screen_recording: Grant,
    pub accessibility: Grant,
    pub microphone: Grant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Grant {
    Granted,
    Denied,
    /// The user has not been asked yet.
    Undetermined,
}

/// The apps actions may land on. The user sets it in the shell; the core only reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum AllowedApps {
    All {},
    /// Bundle identifiers on macOS. An `open` names one of them by its bundle identifier.
    Only {
        apps: Vec<String>,
    },
}

/// The display layout changed. Frames of the old layout can no longer be an action's basis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Displays {
    pub displays: Vec<Display>,
    pub layout: u64,
}

/// The window in front is on this display, from the next frame on. Sent before that frame and only
/// when it is another display than was said last, by a shell with more than one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Front {
    pub display: u32,
}

/// One captured image; its bytes are the message's block.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub frame_id: FrameId,
    pub captured_us: Micros,
    pub geometry: Geometry,
    /// What differs from the previous frame sent, the skipped frames' changes included.
    pub changed: Changed,
    /// Frames captured since the previous one sent and not sent themselves.
    pub skipped: u32,
    /// The latest action whose events were all posted before this capture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_action: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frontmost: Option<Frontmost>,
    /// The pointer in image pixels; absent when it is outside the image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pointer: Option<Point>,
    /// The controls of the front window, after those of its app's small windows above it, from the
    /// system's accessibility data, read after the last change of the picture. Absent when they
    /// were not read: the front window is the shell's own or of an app left out of the picture, or
    /// the system gave none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elements: Option<Elements>,
    /// When each of the shell's steps between capture and sending ended, for the records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stages: Option<FrameStages>,
    pub encoding: ImageEncoding,
}

/// The shell's steps for one frame, each by the time it ended on the shell's clock. The frame is
/// sent right after the last of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FrameStages {
    /// The system handed the picture to the shell.
    pub arrived_us: Micros,
    /// The shell took the frame up to send it; until then it waited behind the frame before.
    pub taken_us: Micros,
    /// The window in front was looked up.
    pub frontmost_us: Micros,
    /// The controls were read; absent when the frame kept the table read before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elements_us: Option<Micros>,
    /// The picture was encoded; absent for a frame sent without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoded_us: Option<Micros>,
    /// The steps the frame went without although its picture changed, because of how the core
    /// asked the shell to perceive ([`Perceive`]); left out when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<FrameStep>,
}

impl Frame {
    /// The controls the frame carries, when they were read on its own picture: a table kept from
    /// an earlier picture ([`FrameStep::Elements`] skipped) may not describe this one.
    pub fn fresh_elements(&self) -> Option<&Elements> {
        let skipped = self
            .stages
            .as_ref()
            .is_some_and(|stages| stages.skipped.contains(&FrameStep::Elements));
        self.elements.as_ref().filter(|_| !skipped)
    }
}

/// A step of the shell's for a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FrameStep {
    /// Reading the controls: the frame's `elements`, if it has any, were read on an earlier
    /// picture.
    Elements,
}

/// The most elements a frame carries.
pub const MAX_ELEMENTS: usize = 300;

/// The most elements a [`WindowElements`] carries.
pub const MAX_WINDOW_ELEMENTS: usize = 1000;

/// The most characters of an element's [`within`](Element::within).
pub const MAX_WITHIN: usize = 40;

/// The controls a shell found in the front window: those whose centre is in the image.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Elements {
    /// In the order the shell found them; at most [`MAX_ELEMENTS`].
    pub items: Vec<Element>,
    /// The window has more: the shell stopped at [`MAX_ELEMENTS`] or at its time limit.
    pub truncated: bool,
}

/// The controls of a window whose frame came with only a part of them (`truncated`), read on
/// beside the frames: no frame waits for this, and it comes up to about a second later. In the
/// frame's order, so that they begin with what the frame's own read found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WindowElements {
    /// The newest frame when the read began: the window is the one it names, the rectangles are
    /// in its image pixels, and what changed on the screen since may not be as read.
    pub frame_id: FrameId,
    /// At most [`MAX_WINDOW_ELEMENTS`].
    pub elements: Elements,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Element {
    pub role: ElementRole,
    /// What it is called: its title, else its description, else its placeholder text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The text around it that tells it from others of its kind and name in the same reading, or
    /// of its kind and without a name: "April" for the button "Report" in April's row. It is what
    /// the smallest thing that holds it and none of them (a row, an item, a card, a group, a
    /// dialog) is called or first says, else the heading it stands under; at most [`MAX_WITHIN`]
    /// characters. Left out for a control whose name is its own, and where the shell found no
    /// such text in its time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<String>,
    /// Its value when short: a text field's text, `on` or `off` for a checkbox. Never a
    /// password field's. A stepper has one only when text can be typed into it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    pub enabled: bool,
    /// Where it is, in image pixels.
    pub rect: Rect,
    /// It is scrolled out of view, `rect` where it would be: only a [`LocateQuery::Name`] that
    /// asks for such controls finds one, and an [`Action::Reveal`] brings it into view.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub out_of_sight: bool,
}

impl Element {
    /// Whether `other` is read just as this one. One of them may lack the text around it: a read
    /// that ran out of time leaves that out, and nothing has changed.
    pub fn reads_as(&self, other: &Element) -> bool {
        let Element {
            role,
            name,
            within,
            value,
            enabled,
            rect,
            out_of_sight,
        } = other;
        self.role == *role
            && self.name == *name
            && (self.within == *within || self.within.is_none() || within.is_none())
            && self.value == *value
            && self.enabled == *enabled
            && self.rect == *rect
            && self.out_of_sight == *out_of_sight
    }
}

impl Elements {
    /// The place in `items` of the control a click at `point` lands on: the smallest in sight
    /// that the point lies in, as a button inside a row.
    pub fn index_at(&self, point: Point) -> Option<usize> {
        let area = |e: &Element| e.rect.w * e.rect.h;
        self.items
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.out_of_sight && e.rect.holds(point))
            .min_by(|(_, a), (_, b)| area(a).total_cmp(&area(b)))
            .map(|(index, _)| index)
    }

    /// That control ([`Elements::index_at`]).
    pub fn at(&self, point: Point) -> Option<&Element> {
        self.index_at(point).map(|index| &self.items[index])
    }

    /// Whether `other` lists the same controls, each read just as here ([`Element::reads_as`]).
    pub fn read_as(&self, other: &Elements) -> bool {
        self.truncated == other.truncated
            && self.items.len() == other.items.len()
            && (self.items.iter().zip(&other.items)).all(|(a, b)| a.reads_as(b))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ElementRole {
    Button,
    Link,
    TextField,
    SearchField,
    PasswordField,
    TextArea,
    ComboBox,
    Checkbox,
    Switch,
    RadioButton,
    Tab,
    PopUpButton,
    MenuButton,
    MenuItem,
    /// A row of a list or a table.
    Row,
    Slider,
    DisclosureTriangle,
    Stepper,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Geometry {
    /// The image's width and height in pixels.
    pub image: [u32; 2],
    /// The part of the desktop the image shows, in global points.
    pub source: Rect,
    pub display: u32,
    /// The layout the frame was captured under ([`Displays::layout`]).
    pub layout: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Changed {
    /// The first frame, or one whose changes are not known as rectangles.
    Everything {},
    /// Rectangles in image pixels.
    Rects { rects: Vec<Rect> },
    /// A heartbeat: nothing changed.
    Nothing {},
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Frontmost {
    pub app: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle_id: Option<String>,
    pub pid: i64,
    /// The app's window with the keyboard; its topmost one when the app does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<Window>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ImageEncoding {
    Jpeg,
    Png,
}

/// Who may act now. Sent on every change of the right to act; each change is a new epoch, so the
/// previous holder's actions still on their way are refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Holder {
    pub epoch: Epoch,
    pub holder: Party,
    pub reason: HolderReason,
    /// The request this grants, when the core asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<u64>,
    /// The keys and mouse buttons the shell let go of: keys by the names commands use, buttons
    /// as `mouse_left`, `mouse_right` and `mouse_middle` (`left` alone is the arrow key).
    pub released: Vec<String>,
    /// The actions the change voided, by id.
    pub dropped: Vec<String>,
    pub at_us: Micros,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Party {
    Agent { name: String },
    User {},
    Nobody {},
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HolderReason {
    Startup,
    /// The core asked.
    Requested,
    /// The user touched the mouse or the keyboard.
    UserInput,
    /// The stop key or button. No request is granted until the user starts again.
    Stop,
    /// Escape twice: the same as stop.
    Escape,
    PermissionLost,
    DisplaysChanged,
    /// The user said something new, typed or with the talk key, while an agent held the right.
    /// The agent keeps it under a new epoch: what it sent before was written for what the user
    /// had said until then, and is void.
    UserSaid,
}

/// The shell would not change the holder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Refused {
    pub request_id: u64,
    pub reason: RefusedReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RefusedReason {
    /// The user's last input is too recent.
    UserActive,
    Stopped,
}

/// What became of an action. Every action gets at least one; `queued` is the only one that is not
/// the last.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub action_id: String,
    pub status: ReceiptStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<Reason>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub times: Times,
    /// The keys and mouse buttons held down after it, named as in [`Holder::released`].
    pub held: Vec<String>,
    /// How far an interrupted action got.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<Progress>,
    /// How the shell carried it out, for an action that reached the machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub way: Option<Way>,
}

/// How the shell carried out an action, and why that way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Way {
    pub by: Means,
    /// In plain words: what in the controls or the action decided it.
    pub why: String,
    /// With an `open`: the app it opened its target in, by the id [`Frontmost::bundle_id`] gives,
    /// when the shell can tell. What the open names and what the app calls itself differ (a path,
    /// a web address, a name in another language).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opened: Option<String>,
    /// With a `type`: the pieces of its text that went into a password field, or may have, each
    /// from its first character to the one after its last, counted as in [`Progress`]. Empty when
    /// none did; absent when there is no password field about, or the shell cannot tell. The core
    /// keeps them out of every file it writes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passwords: Option<Vec<[u32; 2]>>,
    /// With a `type`: the control that had the keyboard as its text went out, when the app says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub into: Option<HasKeyboard>,
}

/// The control that has the keyboard, as the app tells it: it need not be in [`Elements`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HasKeyboard {
    /// Absent for one of a kind that [`Elements`] does not name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<ElementRole>,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Means {
    /// Mouse events: the real pointer moved, or a button went down or up where it is.
    Pointer,
    /// Key events only; the pointer stayed where it was.
    Keyboard,
    /// Through the system's accessibility interface, on the control itself: no input events,
    /// and the pointer stayed where it was.
    Accessibility,
    /// By the system, as an `open` is: no input events.
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReceiptStatus {
    Queued,
    /// Its events were posted to the system. Whether they took effect shows in [`Settled`] and in
    /// the next frame.
    Applied,
    /// A check failed; nothing was posted.
    Rejected,
    /// Stopped part of the way: the user took over, or the action was cancelled while it ran.
    Interrupted,
    /// Cancelled at the core's request before it started.
    Cancelled,
    /// Never started: an earlier action of its reply was rejected, or the holder changed.
    Dropped,
    /// The system refused the events.
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    NotHolder,
    /// The basis frame is no longer in the shell's history.
    FrameUnknown,
    LayoutChanged,
    /// The target region changed after the basis frame, another app's window is over it, or the
    /// keyboard is no longer in the window it was in.
    StaleTarget,
    /// The shell has no recent frame to check against.
    CaptureStalled,
    /// It would land in an app the user does not allow acting in, or keeps out of the picture.
    AppNotAllowed,
    ConfirmDenied,
    ConfirmTimeout,
    /// The user was asked about it before, whoever sent it then, and has not said yes: it is
    /// refused without a question until they say or do something.
    NotAgreed,
    PriorRejected,
    UserTakeover,
    Stopped,
    Invalid,
    /// The action id was used before with other content.
    IdReused,
    InjectionFailed,
    CancelledByCore,
    /// The user pressed the talk key: the action was stopped part of the way, or, with the rest
    /// of its reply, not started.
    UserTalking,
    /// The user said something new, typed or spoken, before it ran.
    UserSaid,
    /// The agent's last tries at this target, two unless the user set another number, showed no
    /// effect: another is not made.
    Repeated,
    /// Done through the accessibility interface, and what the shell read back shows that nothing
    /// happened: the box is not ticked, the field does not hold the text.
    NoEffect,
    /// It needs the real pointer and the user kept moving it: it was not posted.
    UserUsingMouse,
    /// What the policy's decision rested on ([`Guard::evidence`]) no longer holds.
    EvidenceChanged,
    /// The policy's decision ran out of time ([`Guard::expires_us`]) before it was posted.
    Expired,
    /// Text or a key after an `open` of its reply, and the window in front once the screen was at
    /// rest was not one of what that opened; or a policy's action, and another app than the one it
    /// works in ([`Guard::process`]) is in front. The detail says what is in front.
    NotInFront,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Times {
    pub received_us: Micros,
    /// When the last check before posting ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_us: Option<Micros>,
    /// When the first event was posted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inject_start_us: Option<Micros>,
    /// When the last event was posted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inject_end_us: Option<Micros>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Progress {
    /// Steps done; of a `type`, how many characters (Unicode scalar values) of its text were
    /// typed, so that the core can say which part of it stands there.
    pub done: u32,
    pub of: u32,
}

/// The screen after an applied action: when it first changed and when it came to rest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Settled {
    pub action_id: String,
    /// Absent when nothing changed before the wait ran out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_change_us: Option<Micros>,
    pub settled_us: Micros,
    /// The first frame captured at rest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_id: Option<FrameId>,
    /// The wait ran out before the screen came to rest.
    pub timed_out: bool,
    /// Nothing changed in [`Settle::no_change_ms`] after the action's last event: it settled
    /// then, and very likely did nothing visible.
    pub no_change: bool,
}

/// A question to the user before an action is posted: when it was put and how it ended. Each
/// `shown` is followed by exactly one other state for its action; `pre_authorized` stands alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Confirmation {
    pub action_id: String,
    pub state: ConfirmationState,
    pub by: Asker,
    /// The question.
    pub text: Wording,
    pub at_us: Micros,
    /// With `shown`: how long the user has to answer before it counts as a no, so that the time
    /// left can be shown wherever the question is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u32>,
    /// With `shown`: the question as facts ([`Confirm::about`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<Box<About>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConfirmationState {
    /// The user is asked; the action waits for the answer.
    Shown,
    Yes,
    No,
    /// No answer in time, which counts as a no.
    TimedOut,
    /// Taken back unanswered: the action will not run.
    Withdrawn,
    /// Not asked: the session is pre-authorized ([`Hello::pre_authorized`]), so it counts as a
    /// yes.
    PreAuthorized,
}

/// Who wants the user's word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Asker {
    /// The model, with `confirm` ([`Act::confirm`]).
    Model,
    /// The shell's own rule about what the action lands on, whatever the model wrote.
    Shell,
}

/// The user said what becomes of the paused task the shell shows. The click that says so is on
/// the shell's own card, so it is not the user taking the machine back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PauseAnswered {
    /// The number of the pause whose Continue or End was pressed, as the shell was told it
    /// (`pause` of the step `pause`). An answer to any other than the one there is does nothing.
    pub pause: u64,
    pub answer: PauseAnswer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PauseAnswer {
    /// The task goes on.
    Continue,
    /// It ends with what is done.
    End,
}

/// The user's word on a [`Question`]. As with [`PauseAnswered`], what answers it is not the user
/// taking the machine back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QuestionAnswered {
    pub question_id: String,
    pub answer: QuestionAnswer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum QuestionAnswer {
    Yes,
    No,
    /// No answer in time, which counts as a no.
    TimedOut,
}

/// The user looked for another folder for the work a [`Question`] is about ([`Confirm::folder`]): the
/// shell took the question off the screen for as long as they did. It is no answer: the question comes
/// again, as a new one, with the folder it is now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QuestionFolder {
    pub question_id: String,
    /// The whole path of the one they chose; left out when they chose none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

/// The user's word on a question about a policy: whether one is to be written, or whether one that is
/// over is kept; or on one about their memory. As with [`PauseAnswered`], what answers it is not the
/// user taking the machine back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PolicyAnswered {
    /// The number of the question, as the shell was told it (`question` of the steps `policy_ask`,
    /// `policy_keep` and `memory`).
    pub question: u64,
    pub answer: PolicyAnswer,
    /// With `keep` and `drop`: the name of the policy it is about, by which it is found also when
    /// another session put the question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PolicyAnswer {
    /// One is to be written.
    Write,
    /// The kept one that was offered is to be used, and gone on from.
    UseKept,
    /// None is to be written in this task.
    NotNow,
    /// The policy that is over is kept, in the place of the one it began from; what was proposed for
    /// the user's memory is kept.
    Keep,
    /// It is not. What a model kept in the user's memory or let go of, and said so, is taken back.
    Drop,
    /// It is not, and no model may propose anything for the user's memory again.
    Never,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UserText {
    pub submission_id: String,
    pub text: String,
    /// The task it is for, where it was given for one: it reaches no other, and begins none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<u64>,
}

/// The words heard so far of what the user is saying with the talk key, all of them each time,
/// from a speech engine that has words before the end. Sent while the key is held and while the
/// final text is made; the final text comes as `user.text`, and only when it counts. The engine
/// may still change these words, so nothing is acted on until that `user.text`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UserWords {
    pub text: String,
}

/// The user began to say something with the talk key, or what they said is known: words that count
/// came as `user.text` just before, and otherwise nothing came of it. The shell posts nothing in
/// between; what the core prepared beforehand must not be begun either, as the words may concern it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UserSpeech {
    pub speaking: bool,
}

/// A piece of what the user says while holding the talk key; its samples (16-bit, little endian)
/// are the message's block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UserAudio {
    pub utterance_id: String,
    /// Counts the utterance's pieces from 0.
    pub index: u32,
    pub rate: u32,
    pub channels: u8,
    /// Present on the last piece.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<AudioEnd>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AudioEnd {
    Released,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Hotkey {
    pub key: HotkeyName,
    pub phase: KeyPhase,
    pub at_us: Micros,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HotkeyName {
    /// Opens the input box, or starts again after a stop.
    Start,
    Talk,
    Stop,
    /// Switches the progress card between its two views. The core does nothing with it.
    Card,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum KeyPhase {
    Down,
    Up,
}

/// A change in the shell's own state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Status {
    pub code: StatusCode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Wording>,
    /// With `permissions_changed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<Permissions>,
    /// With `allowed_apps_changed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_apps: Option<AllowedApps>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StatusCode {
    PermissionsChanged,
    AllowedAppsChanged,
    CaptureStopped,
    CaptureResumed,
    /// The shell can no longer tell the user's input from its own; it lets nobody act.
    InputMonitorFailed,
    /// It can again.
    InputMonitorRecovered,
    /// From the next frame on the screen is hidden from the models: the shell sends the frames'
    /// pictures all black, without the window's title or its controls, and answers no `zoom`
    /// and no `locate`. `detail` says why, in words for the user: the system's Secure Event
    /// Input is on (a password is being typed) or a password manager is in front. Sent before
    /// the first such frame.
    ScreenHidden,
    /// From the next frame on the screen is shown again. Sent before the first frame captured
    /// after the shell found it safe, which carries its picture.
    ScreenShown,
    /// For the records only: when the end of one utterance of the talk key happened. `detail`
    /// holds the shell's times in microseconds and the length of the audio (`key_up_us`,
    /// `asked_us`, `answered_us`, `audio_ms`), and after `no_text=` why it gave no text (it was
    /// cancelled, nothing was heard, or the engine's reason); never the audio or its words.
    UtteranceTimes,
    /// For the records only: Live did not start, or it stopped by itself, on the shell's side
    /// (its microphone or its speakers did not open, gave nothing, or changed and could not go
    /// on). `detail` is the reason, in the words the user was shown. What ends Live in the core
    /// is in the core's own records.
    LiveStopped,
}

/// The text the shell read in the rectangles of an [`Ocr`] request, on the frame it names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OcrResult {
    pub request_id: u64,
    pub frame_id: FrameId,
    /// One for each of the request's rectangles, in its order.
    pub regions: Vec<OcrRegion>,
    /// How long the reading took, from the request's arrival to the result.
    pub elapsed_us: Micros,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OcrRegion {
    /// The rectangle asked about, in the frame's image pixels.
    pub rect: Rect,
    /// The lines read in it, top to bottom; none when it holds no text.
    pub lines: Vec<OcrLine>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OcrLine {
    pub text: String,
    /// Where the line is, in the frame's image pixels.
    pub rect: Rect,
    /// 0 to 1.
    pub confidence: f64,
}

/// An [`Ocr`] request was not read: the shell no longer holds the frame, or the system failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OcrFailed {
    pub request_id: u64,
    /// In plain words.
    pub reason: String,
}

/// The close-up a [`Zoom`] asked for; its picture is the message's block, as a frame's is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ZoomResult {
    pub request_id: u64,
    /// The picture's width and height in pixels.
    pub image: [u32; 2],
    pub encoding: ImageEncoding,
}

/// A [`Zoom`] came to nothing, and why in plain words: the frame it names is no longer known,
/// its rectangle is not on the display, the system refused the capture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ZoomFailed {
    pub request_id: u64,
    pub reason: String,
}

/// What a [`Locate`] found: for a point, the control there, if any; for a name, the controls of
/// the window that bear it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Located {
    pub request_id: u64,
    /// In the image pixels of the request's frame: one at most for a point, [`MAX_LOCATED`] at
    /// most for a name.
    pub elements: Vec<Element>,
    /// For a point with no control: what is there. Absent for a name, for a point on a control,
    /// and when the shell cannot tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<Surface>,
    /// For a point: the app and the window there, when that is an app's ordinary window beside the
    /// one in front. Absent for a name, and on a menu, a panel or what the system shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beside: Option<Frontmost>,
    /// How many controls the shell looked at: for a name, 0 says the window has none.
    pub controls: u32,
    /// The search stopped at its time limit before it had looked at the whole window.
    pub truncated: bool,
    /// How long it took, from the request's arrival to the answer.
    pub elapsed_us: Micros,
}

/// What a point lies on where there is no control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Surface {
    /// A picture whose parts the system does not know: a canvas, a game, a remote desktop, a
    /// window of an app that tells the system nothing of what it shows.
    Canvas,
    /// A page's or a window's own content or background: text, an empty space between controls.
    Content,
}

/// A [`Locate`] was not answered, and why in plain words: the frame is no longer known, the app
/// is left out of the picture, the app did not answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LocateFailed {
    pub request_id: u64,
    pub reason: String,
}

/// The user turned Live on: the session's Live agent opens its session with the model, listens,
/// watches the screen and answers in speech until [`LiveStop`], an error, or its own idle limit.
/// Answered with [`LiveState`]s. The consent to send the screen and the microphone is the
/// shell's to get first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveStart {
    /// Live takes nothing from the microphone: no sound goes to the model, and neither the
    /// shell's voice detection nor its speech engine counts; only words typed for the user reach
    /// it. For tests and automation, where sound in the room must not be taken as the user's.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub text_only: bool,
    /// The shell ended the session before this one while Live was on, for a change of the settings:
    /// the talk goes on where it was, when it is with the same model and can still be had.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub goes_on: bool,
    /// A client outside the shell turned it on, not the user: it is given nothing of their memory.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_client: bool,
}

/// The user turned Live off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveStop {}

/// A piece of the microphone's sound while Live is on, silence included: 20 to 40 ms of samples
/// (16-bit, little endian) as the message's block. Live takes 16 kHz mono; `rate` and `channels`
/// say what the block holds, so that another format ends Live with a reason and is never played
/// to the model as noise. Dropped while Live is off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveMic {
    pub rate: u32,
    pub channels: u8,
}

/// The shell's own voice detection, while Live is on: the user started or stopped speaking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveSpeech {
    pub speaking: bool,
    /// When the detector decided, on the shell's clock.
    pub at_us: Micros,
}

/// While Live is on and no agent holds the right to act, the user pressed a key or a mouse
/// button, scrolled or dragged: not the pointer moving, and not a release. With an agent holding
/// it, the same input is the take-over a [`Holder`] tells; with none, the gate has nothing to
/// tell, and Live must still know: what the model calls after it, it decided before the user did
/// something themselves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveInput {
    /// When the input came, on the shell's clock.
    pub at_us: Micros,
    /// It was typed into the app's own box, which has the keyboard while it is open. Then it is said
    /// whoever holds the right to act.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own_box: bool,
}

/// While Live is on: what the shell's own speech engine, on this machine, wrote down of a short
/// utterance of the user's, from the microphone Live already holds. The model hears the same
/// words a second later; these are for what must not wait for it: an utterance that is only a
/// stop word stops the task under way at once. Any other text changes nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveHeard {
    pub text: String,
    /// When the utterance ended, on the shell's clock.
    pub at_us: Micros,
}

/// The user muted the microphone while Live is on, or unmuted it: Live stays on and goes on seeing
/// the screen, taking typed text and speaking. No [`LiveMic`] comes until it is unmuted, and what
/// was being said when it was muted ends there: a [`LiveSpeech`] that ends it comes before this.
/// Live always begins unmuted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveMuted {
    pub muted: bool,
}

/// The user turned Persistent on or off: whether a task, told its goal once, works on by
/// itself until the goal is reached, waits for what is to come, and pauses when the user takes over.
/// It counts from the next request to a model; turned off, a task that runs ends as any other does,
/// and one that waits goes on from the next frame. Live is not touched by it. Until the first of
/// these the session's configuration says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Persistent {
    pub on: bool,
}

// ---- core to shell ----

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", deny_unknown_fields)]
// An action is the largest message and is moved a few times; the others are made far more often.
#[expect(clippy::large_enum_variant)]
pub enum CoreMessage {
    #[serde(rename = "configure")]
    Configure(Configure),
    #[serde(rename = "holder.request")]
    HolderRequest(HolderRequest),
    #[serde(rename = "act")]
    Act(Act),
    #[serde(rename = "type.more")]
    TypeMore(TypeMore),
    #[serde(rename = "effect")]
    Effect(Effect),
    #[serde(rename = "cancel")]
    Cancel(Cancel),
    #[serde(rename = "question")]
    Question(Question),
    #[serde(rename = "question.over")]
    QuestionOver(QuestionOver),
    #[serde(rename = "show")]
    Show(Show),
    #[serde(rename = "perceive")]
    Perceive(Perceive),
    #[serde(rename = "ocr")]
    Ocr(Ocr),
    #[serde(rename = "zoom")]
    Zoom(Zoom),
    #[serde(rename = "locate")]
    Locate(Locate),
    #[serde(rename = "live.state")]
    LiveState(LiveState),
    #[serde(rename = "live.audio")]
    LiveAudio(LiveAudio),
    #[serde(rename = "live.drop")]
    LiveDrop(LiveDrop),
    #[serde(rename = "live.words")]
    LiveWords(LiveWords),
    #[serde(rename = "live.usage")]
    LiveUsage(LiveUsage),
    #[serde(rename = "live.action")]
    LiveAction(LiveAction),
    #[serde(rename = "live.hold")]
    LiveHold(LiveHold),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Configure {
    pub capture: Capture,
    /// The least time between two actions' first events, in milliseconds.
    pub action_gap_ms: u32,
    pub settle: Settle,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Capture {
    pub target: CaptureTarget,
    /// The image is scaled down to fit this width and height, keeping its shape; never up.
    pub max_image: [u32; 2],
    /// The most frames a second the shell sends; it captures faster than it sends.
    pub max_fps: f64,
    /// A frame is sent this often when nothing changes.
    pub heartbeat_ms: u32,
    /// 0 to 1.
    pub jpeg_quality: f64,
    /// Apps whose windows are left out of the image, as the shell's own are, whose controls are
    /// never read and in whose windows nothing is clicked: bundle identifiers on macOS.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded_apps: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CaptureTarget {
    Display { id: u32 },
    Window { id: u32 },
    App { bundle_id: String },
}

/// When the screen counts as at rest after an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Settle {
    /// At rest: no change for this long.
    pub quiet_ms: u32,
    /// The longest wait for rest.
    pub timeout_ms: u32,
    /// When nothing has changed this long after an action's last event, it is at rest at once
    /// (`no_change` in [`Settled`]). A change that starts later is not the action's.
    pub no_change_ms: u32,
}

/// Asks the shell to give the right to act to an agent, or to take it back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HolderRequest {
    pub request_id: u64,
    /// The agent to hold it; absent to give it up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

/// One action for the shell to check and post.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Act {
    /// The core's idempotency key: a resend with the same content never runs twice.
    pub action_id: String,
    pub epoch: Epoch,
    pub agent: String,
    /// The frame the action was decided on; its coordinates are in that frame's pixels.
    pub basis_frame: FrameId,
    /// The model reply it came from. When one of a reply's actions is rejected the shell drops the
    /// later ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_id: Option<String>,
    /// Of a step of a team's that stands apart from the others of its round, and is a reply by
    /// itself: the reply that those are of. Neither is dropped for the other; text and keys still go
    /// to what an `open` before them in the round opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apart_from: Option<String>,
    pub action: Action,
    pub check: Check,
    /// Ask the user first; the shell posts the action only on a yes, once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<Confirm>,
    /// For an action a policy decided on, without a model: what the decision rested on, which
    /// must still hold when the action is accepted and again right before it is posted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard: Option<Guard>,
    /// The app whose control the target was found to be, by its process: where another app's
    /// window is over it, the shell does nothing. Absent for a target that may be any window's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_pid: Option<i64>,
    /// The control the target was found to be, as it was read then: a question about it that the
    /// user has not said yes to stands for it wherever it has moved since. Absent where no
    /// control is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control: Option<Element>,
    /// Of a `type`: its text is still being written. The rest follows as [`TypeMore`], and the
    /// action is not over before the last of it. Only for a shell that says it can with
    /// [`Capability::TypeMore`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
}

/// What follows of the text of an [`Act`] sent with `more`. The action stays one: its checks and
/// any question to the user are over with its first text, and its one receipt comes when the last
/// of the text is typed. For an action that is over it changes nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TypeMore {
    pub action_id: String,
    /// Goes right after the text sent so far; empty when nothing follows it.
    pub text: String,
    /// The text ends here.
    pub last: bool,
}

/// Whether anything is different on the screen since an action that ran, but for what was changing
/// before it: the gate refuses a target that was tried too often with nothing changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Effect {
    pub action_id: String,
    pub changed: bool,
}

/// What a policy's decision to act rested on. Besides `check`, the gate then also requires the
/// basis frame's front window to be the front window still.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Guard {
    /// The revision of the policy that decided it, for the records.
    pub revision: u64,
    /// A purchase, a submission or another step that must not happen twice: its id, the same
    /// for every try of the same step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transaction: Option<String>,
    /// The app the policy works in, by its process: the one in front when the policy was given,
    /// or one it opened since. The action goes to no other. Absent where the shell has not said
    /// which app is in front.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process: Option<i64>,
    /// The decision is void after this time on the shell's clock. The time the user is asked
    /// about the action does not count.
    pub expires_us: Micros,
    /// Each must still hold.
    pub evidence: Vec<Evidence>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Evidence {
    /// No frame after the basis frame changed this rectangle of it: also where the screen was
    /// changing by itself, which other checks let pass.
    Unchanged { rect: Rect },
    /// The newest frame's controls hold exactly one control of this role and name, with this
    /// value (absent: none) and this enabled state.
    Control {
        role: ElementRole,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
        enabled: bool,
        /// Where the decision saw it, in the frame's pixels: the control must still cover this
        /// rectangle's centre, where a click on it goes. Absent: it may be anywhere.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rect: Option<Rect>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    /// Where a point is absent the action happens at the pointer.
    Click {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<Point>,
        button: Button,
        /// 1 to 3.
        count: u8,
        modifiers: Vec<String>,
    },
    MouseDown {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<Point>,
        button: Button,
    },
    MouseUp {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<Point>,
        button: Button,
    },
    Move {
        to: Point,
    },
    Drag {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<Point>,
        to: Point,
        button: Button,
        modifiers: Vec<String>,
    },
    /// `dx` and `dy` in lines: positive is right and down.
    Scroll {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<Point>,
        dx: f64,
        dy: f64,
        modifiers: Vec<String>,
    },
    Type {
        text: String,
    },
    /// Press the keys together and let go, `repeat` times: `["cmd", "l"]`. Keys have the names of
    /// `realtime-agent-core/crates/protocol/src/keys.rs`, here and wherever an action names one.
    /// What `delete` deletes is up to the machine: it is the key so labelled. A key the computer
    /// itself takes, such as `volumeup`, comes alone, and goes to no window.
    Key {
        keys: Vec<String>,
        repeat: u32,
    },
    KeyDown {
        keys: Vec<String>,
    },
    KeyUp {
        keys: Vec<String>,
    },
    HoldKey {
        keys: Vec<String>,
        duration_ms: u32,
    },
    Wait {
        ms: u32,
    },
    /// Let go of every key and mouse button the shell holds.
    ReleaseAll {},
    /// Open an app, a folder, a file or a web page, as a click in the Dock or in Finder would.
    /// `target` is an app's name or bundle id, a path that starts with `/` or `~`, or an http or
    /// https URL. The shell finds what it names.
    Open {
        target: String,
        /// For a path or a URL: the app to open it in, by its name or bundle id, found as an app
        /// target is. Absent: the app the system opens it in, such as the default browser.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app: Option<String>,
        /// For an app that runs more than once: the processes the agent has worked in, the latest
        /// first. The first of them that is this app is gone back to; without one, the shell goes
        /// to the copy whose window is nearest to the front.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        prefer: Vec<i64>,
        /// For an app that runs: the window of it to bring to the front. Absent: the app's own
        /// choice.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<u32>,
    },
    /// Scroll the front window's control of this role and exact name into view, through the
    /// system's accessibility data: the pointer stays where it is. It fails when no control out
    /// of view is called so. `rect` is where it was found, in the image pixels of `basis_frame`:
    /// of several called so the one there is meant, and it fails when none is.
    Reveal {
        role: ElementRole,
        name: String,
        rect: Rect,
    },
}

impl Action {
    /// The wire tag for progress updates. Reading it should not allocate a JSON
    /// object or copy the whole text of a typing command on the way to the gate.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Click { .. } => "click",
            Self::MouseDown { .. } => "mouse_down",
            Self::MouseUp { .. } => "mouse_up",
            Self::Move { .. } => "move",
            Self::Drag { .. } => "drag",
            Self::Scroll { .. } => "scroll",
            Self::Type { .. } => "type",
            Self::Key { .. } => "key",
            Self::KeyDown { .. } => "key_down",
            Self::KeyUp { .. } => "key_up",
            Self::HoldKey { .. } => "hold_key",
            Self::Wait { .. } => "wait",
            Self::ReleaseAll {} => "release_all",
            Self::Open { .. } => "open",
            Self::Reveal { .. } => "reveal",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    Left,
    Right,
    Middle,
}

/// What must be unchanged since the basis frame for the action to be posted. Whatever it says,
/// the shell also checks the epoch, that it still has the basis frame, and the layout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Check {
    /// By the action: around a click's point, at both ends of a drag, the frontmost window for
    /// keys, text and a reveal, nothing for a scroll at a point, a wait, a release or an open.
    Auto {},
    /// These rectangles of the basis frame.
    Regions {
        rects: Vec<Rect>,
    },
    /// The frontmost window is the same one.
    Focus {},
    Skip {},
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Confirm {
    pub text: Wording,
    /// No answer for this long is a no.
    pub timeout_ms: u32,
    /// Of the shell's own question: the same as facts, for whoever shows it in words and in a
    /// language of its own. Left out of a model's question and of one about an app that the user
    /// keeps out of the picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<Box<About>>,
    /// Of a [`Question`] about work that has not begun: the folder it would be done in, which the user
    /// may change first ([`QuestionFolder`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

/// What a question before an action is about. Each part is there only when it is certain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct About {
    pub does: Does,
    /// The message that goes out, whole, as it was typed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sends: Option<String>,
    /// What the window's field for the recipient holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// The same text went out there this long ago ([`Micros`] in whole seconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_before_s: Option<u64>,
    /// The name of the control that is pressed, or of the field a key is pressed in, as its app has
    /// it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control: Option<String>,
    /// The kind of that control, when it has a name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<ElementRole>,
    /// The keys that are pressed, as a keyboard of the system labels them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys: Option<String>,
    pub app: String,
    /// The names of what is selected, for what deletes that: the first five, as the app has them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub what: Vec<String>,
    /// How many more are selected than are named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more: Option<usize>,
    /// How many tabs go with the window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tabs: Option<usize>,
    /// The user may say yes to all of this kind for the rest of the task. The gate says so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub whole_task: bool,
}

/// What an action would do, by the name of what it presses, or by the key and what has the keyboard.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Does {
    Send,
    Publish,
    Submit,
    Share,
    Pay,
    Buy,
    Delete,
    /// What is selected goes to the Trash, from which it can be taken back.
    Trash,
    /// The Trash is emptied.
    Empty,
    /// Changes are thrown away.
    Discard,
    /// Something is allowed to an app, a person or a site.
    Grant,
    Quit,
    /// A window goes that has changes which are not saved.
    CloseUnsaved,
    /// A window goes with all its tabs.
    CloseTabs,
    /// A command that is typed in a terminal runs.
    Run,
    /// What is pasted into a terminal runs, if it has a line end.
    Paste,
    Move,
    Rename,
    /// Something kept is changed or removed.
    Change,
    /// Text goes into a password field, or may go into one.
    Password,
    /// One of the words the user is asked about, and nothing more is known of it.
    Press,
}

impl Does {
    /// It can be made good again, and may be allowed for the rest of a task with one yes.
    pub fn harmless(self) -> bool {
        matches!(self, Self::Quit | Self::Paste | Self::Move | Self::Rename)
    }
}

/// Asks the user about something that is no action on the screen: work that a command-line agent
/// is to do. The shell shows it as it shows an action's `confirm`, one after the other when
/// several are asked, each with its whole time to answer, and answers with [`QuestionAnswered`].
/// [`Hello::pre_authorized`] does not answer it: that yes is for what the task does on the screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub question_id: String,
    pub confirm: Confirm,
}

/// The question is taken back: no answer to it counts any more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QuestionOver {
    pub question_id: String,
}

/// Takes back actions that have not started; one that is running is interrupted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Cancel {
    pub target: CancelTarget,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CancelTarget {
    Actions {
        action_ids: Vec<String>,
    },
    /// Every action of one model reply; the shell also refuses its later ones.
    Reply {
        reply_id: String,
    },
}

/// What the shell shows the user. A field left out keeps what is shown.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Show {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<ShowState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<ShowText>,
    /// What the session has spent so far.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ShowState {
    Idle,
    Listening,
    Thinking,
    Acting,
    WaitingUser,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShowText {
    /// One reply's pieces share an id.
    pub id: String,
    pub text: Wording,
    /// Add to the text shown under this id, in place of replacing it.
    pub append: bool,
}

/// How the shell captures and reads the screen from now on, until the next `perceive`. Password
/// fields stay masked and left-out apps stay out of the picture in every mode.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Perceive {
    pub mode: PerceiveMode,
    /// The most frames a second the shell sends, in place of [`Capture::max_fps`].
    pub max_fps: f64,
    /// When the shell reads the front window's controls.
    pub elements: ElementsWhen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PerceiveMode {
    /// As configured: what the shell does when no `perceive` came.
    Normal,
    /// For a policy that acts on every frame: no frame waits for the controls, and the
    /// frame's `stages` say what was skipped.
    Motion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ElementsWhen {
    /// After the picture changed, as in `normal`.
    OnChange,
    EveryFrame,
    /// Never: frames carry no controls.
    Off,
}

/// Read the text in these rectangles of a frame the shell still holds. Answered with one
/// `ocr.result` or one `ocr.failed`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ocr {
    pub request_id: u64,
    pub frame_id: FrameId,
    /// In the frame's image pixels; at least one. One that reaches beyond the image is only for a
    /// shell with [`Capability::PageText`].
    pub rects: Vec<Rect>,
}

/// Capture a part of the screen anew at the display's own pixels, as it is now: a close-up a
/// model asked for, to read small text or to point at a small control. Password fields are
/// blacked out and left-out apps stay out of it, as in a frame. Answered with one `zoom.result`
/// or one `zoom.failed`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Zoom {
    pub request_id: u64,
    /// A frame the shell sent lately: its geometry says where on the desktop `rect` is.
    pub frame_id: FrameId,
    /// In that frame's image pixels, inside its image.
    pub rect: Rect,
    /// The close-up is scaled down to fit this width and height, keeping its shape; it is never
    /// larger than the display's own pixels under `rect`.
    pub max_image: [u32; 2],
}

/// Look a control up in the system's accessibility data now, beyond the frame's table: a shell
/// says it can with [`Capability::Locate`]. Answered with one `located` or one `locate.failed`.
/// The controls of an app left out of the picture are never read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Locate {
    pub request_id: u64,
    /// A frame the shell sent lately: its geometry says where on the desktop the query's points
    /// are, and the answer's rectangles are in its image pixels.
    pub frame_id: FrameId,
    pub query: LocateQuery,
}

/// The most controls a [`Located`] holds.
pub const MAX_LOCATED: usize = 20;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LocateQuery {
    /// The control a click at this point lands on: what the system finds at the point, or the
    /// nearest of its parents that is a control. Whatever window is there.
    Point { at: Point },
    /// The controls of this window, in sight, that have every word of `name` in their name or in
    /// the text around them ([`Element::within`]), one at least in their name: words are
    /// runs of letters and digits, compared without case; one written without spaces (Chinese) is
    /// looked for inside the name. At most [`MAX_LOCATED`], read for at most 150 ms, or 800 ms
    /// with `out_of_sight`: a long page has many more out of view than in it.
    Name {
        name: String,
        /// The window's app and the window server's number for it, as the frame's
        /// [`Frontmost`] gives them.
        pid: i64,
        window: u32,
        /// Those scrolled out of view too, after the ones in sight and each marked so
        /// ([`Element::out_of_sight`]).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        out_of_sight: bool,
    },
}

/// Whether a shell types the sign as the Return key: each sign that ends a line.
pub fn is_line_end(sign: char) -> bool {
    matches!(
        sign,
        '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

/// A control that the user was asked about and has not said yes to: Space does not press it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotOn {
    pub role: ElementRole,
    pub name: String,
    /// Why, for whoever sent the action.
    pub why: String,
}

/// Whether `target` begins as a path of Windows does, with a drive or a server: `C:\Users`,
/// `d:/notes`, `\\server\share`.
pub fn is_windows_path(target: &str) -> bool {
    match target.as_bytes() {
        [drive, b':', b'\\' | b'/', ..] => drive.is_ascii_alphabetic(),
        [b'\\', b'\\', first, ..] => first.is_ascii_alphanumeric(),
        _ => false,
    }
}

/// How Live stands; sent on every change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveState {
    pub state: LivePhase,
    /// In words for the user: with `error`, and with an `off` the user did not ask for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<Wording>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LivePhase {
    /// Live is off: the microphone need not be sent.
    Off,
    /// The session with the model is being opened, or opened again.
    Connecting,
    /// Open, and the model is quiet.
    Listening,
    /// The model's voice is coming.
    Speaking,
    /// An action of the model is on its way through the gate; it wins over `speaking`.
    Acting,
    /// Live ended without being asked to, and is off.
    Error,
}

/// A piece of the model's voice to play after what is queued; its samples (16-bit, little
/// endian) are the message's block, in the format the model's provider sends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveAudio {
    pub rate: u32,
    pub channels: u8,
}

/// Stop playing now and throw away the voice that is queued: the user started to speak over the
/// model, or Live went off. A [`LiveAudio`] after it is to be played.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveDrop {}

/// While Live is on and a task's agent works, the user began to speak: with `on`, the shell
/// posts no new action and asks no question until `on` is false. The action at the executor is
/// finished, what is queued waits and nothing is dropped; the holder keeps the right to act. It
/// is not a stop: Live's model hears what the user says and decides whether the task stops,
/// gets new words or goes on. A hold ends by itself when the right to act changes hands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveHold {
    pub on: bool,
}

/// Words said in Live, as text. The pieces of one utterance share an `id`; each piece is added
/// to the ones before it and carries its own spaces.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveWords {
    pub who: Speaker,
    pub id: String,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Speaker {
    User,
    Agent,
}

/// What Live has used since its [`LiveStart`], sent when the provider reports usage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Absent when the model's configuration has no prices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
}

/// What became of a command of the Live agent's, for the user to see: Live has no task, so no
/// progress card follows what it does. One for each command that reached the gate, when its
/// call is answered, and one for a call the core refused before the gate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveAction {
    /// The command as the model wrote it: `(Send) click 494 213`.
    pub line: String,
    /// `applied` when it ran; else what a receipt would say of it.
    pub status: ReceiptStatus,
    /// The gate's reason, when the gate did not run it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<Reason>,
    /// In words for the user, why the core refused it before the gate: it named a control that
    /// is not on the screen, the call had more than three commands. With `applied`, that the
    /// screen does not show that it worked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Wording>,
}

/// The JSON Schema of both directions' messages.
pub fn schema() -> serde_json::Value {
    serde_json::json!({
        "protocol": PROTOCOL,
        "shell_to_core": schemars::schema_for!(ShellMessage),
        "core_to_shell": schemars::schema_for!(CoreMessage),
    })
}
