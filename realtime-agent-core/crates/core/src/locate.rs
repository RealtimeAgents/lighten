//! Where an action that points lands. A model says what it means to click, by a name and a
//! point; one fixed flow, the same for every caller (Live, a task's agent, a policy, an MCP
//! client), decides the point or refuses, and says how it decided.
//!
//! There is one reason to refuse: what was named and where it points contradict each other. Then the
//! model is told what is there, and decides: else Pause is clicked for Play when the controls table
//! was cut short. What the system does not know of contradicts nothing: the line of a chart in Excel
//! and the rows of a video are no controls to it, and a click on them is not held back.
//!
//! - A number of the list the model was given: the control of that number, when it is still there
//!   and the name written with it is its name ([`How::Number`]). One that the newest table does not
//!   have is looked for once more in the window, by its name: it is the same where it was.
//! - A name, alone or with the text that tells its control from others of that name, as the list
//!   has them (`Report — April`, [`Element::within`]), and a point, first answer wins:
//!   1. The control at the point, from the frame's table or, when the table is cut short, from
//!      the shell. Bearing the name, it is the target ([`How::PointChecked`]).
//!   2. The controls that bear the name, in the frame's table or, when it is cut short, in the
//!      window's whole tree, which the shell searches. One is the target ([`How::Name`]); of
//!      several, the one the point lies on, else the one that a model asked which is meant is
//!      sure of, when one is configured for that ([`How::Chosen`], `which.rs`).
//!   3. The text on the picture that reads as the name, where that is looked at
//!      ([`How::Text`], `reading.rs`): of several, as with the controls.
//!   4. The pointing model, when one is configured ([`How::Sight`]).
//!   5. The model's own point ([`How::PointOnly`]).
//! - A point alone: that point.
//!
//! A point nothing vouches for, a control's name or number, is used only in the app the agent is
//! working in ([`Away`]): else a click meant for the browser goes into a terminal that has come to
//! the front meanwhile. Whether the picture around the point is still what the model saw is the
//! gate's to check, for every action.
//!
//! This file decides; `session/action/locate.rs` asks the shell and the models for it.

use std::collections::BTreeMap;

use ra_commands::split_description;
use ra_protocol::{
    Action, Element, ElementRole, Elements, FrameId, Frontmost, OcrLine, Point, Rect,
};
use ra_words::{Wording, say};
use serde::Serialize;

use crate::control_words::{ControlWords, described};
use crate::numbers::Meant;
use crate::prompt;
use crate::reading::{self, Spot};

/// The most names of controls the model is told when it named one that is not there.
const NAMES_TOLD: usize = 5;

/// The point of a target that is looked for by its name alone: no control is there, and it
/// tells no two apart.
pub(crate) const NOWHERE: Point = [f64::NEG_INFINITY; 2];

/// How a target was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum How {
    /// By its number in the list of controls the model was given.
    Number,
    /// By its name, among the window's controls.
    Name,
    /// The model's point lies on a control that bears the name it gave.
    PointChecked,
    /// Several fit as well, and a model that was asked which of them is meant was sure of it.
    Chosen,
    /// The text read off the picture says it there: no control bears the name.
    Text,
    /// The pointing model found it on the picture: the window has no control to check it by.
    Sight,
    /// The model's own point: it named nothing, or nothing there is called so.
    PointOnly,
}

/// How far the point can be trusted: a control's own place, a model's finding on the picture, or
/// a model's guess nothing checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Confidence {
    High,
    Medium,
    Low,
}

/// Where the action goes, and how that was decided.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct Found {
    /// In the image pixels of the frame the action was decided on.
    pub(crate) at: Point,
    pub(crate) how: How,
    pub(crate) confidence: Confidence,
    /// The control it lands on, when one is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) control: Option<Element>,
    /// The frame whose controls showed it there, which the gate is to check it on; `None` for
    /// the frame the action was decided on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) frame: Option<FrameId>,
    /// The number the model named it by, or the one in the list of a control that was chosen.
    #[serde(skip)]
    pub(crate) number: Option<u32>,
    /// The app whose control it is, when that is the one in front ([`Locating::in_front`]).
    #[serde(skip)]
    pub(crate) pid: Option<i64>,
}

impl Found {
    fn on(element: &Element, how: How) -> Self {
        Self::at(centre(&element.rect), element, how)
    }

    fn at(at: Point, element: &Element, how: How) -> Self {
        Self {
            at,
            how,
            confidence: Confidence::High,
            control: Some(element.clone()),
            frame: None,
            number: None,
            pid: None,
        }
    }

    /// A point that is where it was said, whatever lies there.
    pub(crate) fn given(at: Point) -> Self {
        Self {
            at,
            how: How::PointOnly,
            confidence: Confidence::Low,
            control: None,
            frame: None,
            number: None,
            pid: None,
        }
    }

    /// In a few words, for a reviewer and the records: "by its name: button `Send`".
    pub(crate) fn words(&self) -> String {
        let how = match self.how {
            How::Number => "by its number in the list",
            How::Name => "found by its name",
            How::PointChecked => "the point checked against its name",
            How::Chosen => "one of several alike, chosen by the model asked which is meant",
            How::Text => "found by the text on the picture",
            How::Sight => "found on the picture by the pointing model",
            How::PointOnly => "the model's own point, unchecked",
        };
        match &self.control {
            Some(control) => format!("{how}: {}", named(control)),
            None => how.to_string(),
        }
    }
}

/// Whether `now` is the control `was`, which a read missed: of its kind and name, beside the same text and in
/// its place. Another row's button that moved up there has other text beside it.
fn is_there_again(now: &Element, was: &Element) -> bool {
    let ([ax, ay], [bx, by]) = (centre(&now.rect), centre(&was.rect));
    let near = was.rect.w.min(was.rect.h) / 2.0;
    now.enabled
        && (now.role, &now.name, &now.within) == (was.role, &was.name, &was.within)
        && (ax - bx).hypot(ay - by) <= near
}

/// Another app is in front than the one the agent is working in: each app's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Away {
    pub(crate) front: String,
    pub(crate) own: String,
    /// The user may have gone there to stay, and is asked.
    pub(crate) asks: bool,
}

/// Why nothing is clicked: what the model named and where it points contradict each other.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Missed {
    /// No control bears the name, and the point is on one that is called otherwise, of the window
    /// `beside` the one in front when it is of that: with the labels that come closest. No control
    /// is at the point of a target that is looked for by its name alone.
    Nothing {
        closest: Vec<String>,
        under: Option<Element>,
        beside: Option<Box<Frontmost>>,
    },
    /// More than one does, and the point lies on none of them: each as its kind and label.
    Several(Vec<String>),
    /// The number stands for this control now, another than the one written with it or one that is
    /// disabled, or for nothing on the screen.
    Number(u32, Option<Element>),
    /// The target is not found in the app in front, and the agent is working in another.
    Away(Away),
}

impl Missed {
    /// What the model is told, about the name it wrote; `number` is what a control is called by
    /// in the list the model was given, if it has a number there.
    pub(crate) fn for_model(&self, name: &str, number: impl Fn(&Element) -> Option<u32>) -> String {
        match self {
            Missed::Nothing {
                closest,
                under,
                beside,
            } => {
                let mut told = format!("no control called `{name}` is in the front window.");
                if let Some(under) = under {
                    let of = beside.as_deref().map(a_window);
                    let of = of.map_or(String::new(), |of| format!(", in {of}"));
                    let under = told_as(under, number(under));
                    told.push_str(&format!(" Your point is on the {under}{of}."));
                }
                if !closest.is_empty() {
                    let closest = closest.join("`, `");
                    told.push_str(&format!(
                        " The controls there that come closest: `{closest}`."
                    ));
                }
                told
            }
            Missed::Several(fits) => format!(
                "more than one control could be `{name}`, and your point is on none of them: {}.",
                fits.join(", ")
            ),
            Missed::Number(number, None) => {
                format!("nothing in the front window is #{number} now.")
            }
            Missed::Number(number, Some(now)) if !now.enabled => {
                format!("#{number} is the {}, which is disabled now.", named(now))
            }
            Missed::Number(number, Some(now)) => {
                let not = match name {
                    "" => ", and was called something else when you looked".to_string(),
                    name => format!(", not `{name}`"),
                };
                let hint = match label(now).is_empty() {
                    true => format!(" What has no name is written `#{number} \"\"`."),
                    false => String::new(),
                };
                format!("#{number} is the {} now{not}.{hint}", named(now))
            }
            Missed::Away(Away { front, own, asks }) => {
                let then = match asks {
                    true => format!(
                        "Do not go back by yourself: ask the user whether to go back to {own} or \
                         to go on in {front}, and `open` the one they say."
                    ),
                    false => {
                        format!("`open {own}` to go back to it, or `open {front}` to go on there.")
                    }
                };
                format!(
                    "{front} is in front now, you were working in {own}, and what you point at \
                     was not found in {front}. {then}"
                )
            }
        }
    }

    /// For the user, after the command: a few words, with the name the model wrote.
    pub(crate) fn for_user(&self, name: &str) -> Wording {
        match self {
            Missed::Nothing { .. } => say!("missed.nothing", name = name),
            Missed::Several(_) => say!("missed.several", name = name),
            Missed::Number(number, None) => say!("missed.number", number = number.to_string()),
            Missed::Number(number, Some(now)) => {
                let (number, now_is) = (number.to_string(), named(now));
                match name {
                    _ if !now.enabled => say!("missed.disabled", number = number, now = now_is),
                    "" => say!("missed.other", number = number, now = now_is),
                    name => say!("missed.renamed", number = number, now = now_is, name = name),
                }
            }
            Missed::Away(Away { front, own, .. }) => say!("missed.away", front = front, own = own),
        }
    }
}

/// "the window `Inbox` of Google Chrome".
fn a_window(of: &Frontmost) -> String {
    let title = of
        .window
        .as_ref()
        .and_then(|window| window.title.as_deref());
    match title.map(str::trim).filter(|title| !title.is_empty()) {
        Some(title) => format!("the window `{}` of {}", prompt::quoted(title), of.app),
        None => format!("a window of {}", of.app),
    }
}

/// What a model says it means.
#[derive(Debug, Clone)]
pub(crate) struct Want {
    /// As written: "Send button", "搜索框"; empty for a point alone.
    pub(crate) said: String,
    /// The label's words, without the kind.
    wanted: String,
    /// The kinds of control the name allows; `None` for any.
    kinds: Option<Vec<ElementRole>>,
    pub(crate) at: Point,
    by: By,
    /// A drag begins there: where on the control counts, as in a text.
    drags: bool,
}

/// What a target is told by.
#[derive(Debug, Clone)]
enum By {
    Name,
    /// The number, and the control it stands for now, as it was last seen.
    Number(u32, Option<Meant>),
    /// The point alone.
    Point,
}

impl Can {
    /// Nobody is asked, and nothing is known of the agent.
    pub(crate) const NOTHING: Self = Self {
        asks: false,
        saw: false,
        shell: false,
        window: false,
        text: false,
        sight: false,
        choose: false,
        away: None,
    };
}

impl Want {
    /// By a number of the list, and not by a name or a point.
    pub(crate) fn is_numbered(&self) -> bool {
        matches!(self.by, By::Number(..))
    }

    /// What the action of `line` means to act on: what the line names, else its point alone.
    /// `None` for an action without a point, and for letting go of a button at a bare one, which
    /// is never held back. `own` are the configuration's words for the kinds of controls
    /// ([`crate::Config::control_words`]).
    pub(crate) fn of(
        line: &str,
        action: &Action,
        own: &BTreeMap<String, ControlWords>,
    ) -> Option<Self> {
        let at = point(action)?;
        match (split_description(line).0, action) {
            (Some(said), _) => Some(Self {
                drags: matches!(action, Action::Drag { .. }),
                ..Self::described(said, at, own)
            }),
            (None, Action::MouseUp { .. }) => None,
            (None, _) => Some(Self::point(at)),
        }
    }

    /// What a model's description names: "the Search box" is "search" among the text controls.
    fn described(said: &str, at: Point, own: &BTreeMap<String, ControlWords>) -> Self {
        let (wanted, kinds) = described(said, own);
        Self {
            said: said.trim().to_string(),
            wanted,
            kinds: kinds.map(<[ElementRole]>::to_vec),
            at,
            by: By::Name,
            drags: false,
        }
    }

    /// One control of the frame's table, as a policy names it: its role and its exact name.
    pub(crate) fn control(role: ElementRole, name: &str, at: Point) -> Self {
        Self {
            said: format!("{name} {}", prompt::role_words(role)),
            wanted: name.to_string(),
            kinds: Some(vec![role]),
            at,
            by: By::Name,
            drags: false,
        }
    }

    /// The control of a number in the list the model was given, with the name it wrote to check
    /// the number by; `control` is what the number stands for now, `None` for nothing.
    pub(crate) fn numbered(number: u32, name: Option<&str>, control: Option<Meant>) -> Self {
        let name = name.unwrap_or_default().trim();
        Self {
            said: name.to_string(),
            wanted: name.to_string(),
            kinds: None,
            at: (control.as_ref()).map_or([0.0, 0.0], |meant| centre(&meant.element.rect)),
            by: By::Number(number, control),
            drags: false,
        }
    }

    /// The point `at` of an action that names nothing.
    pub(crate) fn point(at: Point) -> Self {
        Self {
            said: String::new(),
            wanted: String::new(),
            kinds: None,
            at,
            by: By::Point,
            drags: false,
        }
    }
}

/// What may be asked besides the frame's table, and what holds for the agent that acts.
#[derive(Debug, Clone)]
pub(crate) struct Can {
    /// Something may be asked at all: not for a policy, which acts at the pace of the frames.
    pub(crate) asks: bool,
    /// Whoever points has seen the screen: where nothing is called as it wrote, its point counts.
    /// Not a policy, which names a control of the frame, nor commands prepared for a screen that
    /// was still to come (`awaited.rs`).
    pub(crate) saw: bool,
    /// The shell answers [`ra_protocol::Locate`].
    pub(crate) shell: bool,
    /// The shell may be asked about this window by name: the frame names it.
    pub(crate) window: bool,
    /// The text on the picture may be read.
    pub(crate) text: bool,
    /// A pointing model is configured.
    pub(crate) sight: bool,
    /// So is somebody who says which of several controls is meant.
    pub(crate) choose: bool,
    /// Another app is in front than the agent's.
    pub(crate) away: Option<Away>,
}

/// What a question to the shell asks.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Query {
    /// The control at this point.
    Point(Point),
    /// The controls that bear these words.
    Name(String),
}

/// What the shell answered.
pub(crate) struct Answer {
    pub(crate) elements: Vec<Element>,
    /// The window a point is on, when that is another than the one in front.
    pub(crate) beside: Option<Frontmost>,
}

/// What the flow needs next.
pub(crate) enum Next {
    Done(Result<Found, Missed>),
    /// Ask the shell; its answer goes to [`Locating::answered`].
    Shell(Query),
    /// Ask the shell for the text on the picture; it goes to [`Locating::read`].
    Read,
    /// Ask the pointing model where the target is; its answer goes to [`Locating::seen`].
    Sight,
    /// Ask which of [`Locating::several`] is meant; the answer goes to [`Locating::chosen`].
    Choose,
}

/// One of several that fit a target as well.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub(crate) enum Fit {
    Control(Element),
    /// Text on the picture, of no control that is known.
    Text(Spot),
}

impl Fit {
    pub(crate) fn rect(&self) -> &Rect {
        match self {
            Fit::Control(control) => &control.rect,
            Fit::Text(spot) => &spot.rect,
        }
    }

    pub(crate) fn out_of_sight(&self) -> bool {
        matches!(self, Fit::Control(control) if control.out_of_sight)
    }

    /// What it is called, or says.
    pub(crate) fn name(&self) -> &str {
        match self {
            Fit::Control(control) => control.name.as_deref().unwrap_or_default(),
            Fit::Text(spot) => &spot.text,
        }
    }
}

/// One target being located.
pub(crate) struct Locating {
    pub(crate) want: Want,
    table: Option<Elements>,
    can: Can,
    /// The control at the point, once known: `Some(None)` for none.
    under: Option<Option<Element>>,
    /// The shell said what is at the point, and which window beside the front one that is of.
    looked: bool,
    beside: Option<Frontmost>,
    /// The controls the shell found by the name.
    named: Option<Vec<Element>>,
    /// The shell failed once: it is not asked again for this target.
    shell_failed: bool,
    /// The text on the picture, once it was asked for: no line when it could not be read.
    lines: Option<Vec<OcrLine>>,
    sight_asked: bool,
    /// The text around the control the model saw at its point, when others there bear its name:
    /// what tells the one it means from them once they moved.
    row: Option<String>,
    /// Those that fit as well as each other, once it is asked which of them is meant.
    pub(crate) several: Vec<Fit>,
}

impl Locating {
    /// Starts locating `want` on a frame whose controls are `table`, as read with it; `saw` are
    /// those of the frame the model decided on.
    pub(crate) fn start(
        want: Want,
        saw: Option<&Elements>,
        table: Option<&Elements>,
        can: Can,
    ) -> (Self, Next) {
        let nowhere = want.at == NOWHERE;
        let mut locating = Self {
            want,
            table: table.cloned(),
            can,
            under: nowhere.then_some(None),
            looked: false,
            beside: None,
            named: None,
            shell_failed: false,
            lines: None,
            sight_asked: false,
            row: None,
            several: Vec::new(),
        };
        locating.row = saw.and_then(|saw| locating.row_of(saw));
        let next = locating.next();
        (locating, next)
    }

    /// The shell's answer to the last [`Next::Shell`], or why it gave none.
    pub(crate) fn answered(&mut self, query: &Query, answer: Result<Answer, String>) -> Next {
        match (query, answer) {
            (_, Err(_)) => self.shell_failed = true,
            (Query::Point(_), Ok(answer)) => {
                self.looked = true;
                self.beside = answer.beside;
                self.under = Some(answer.elements.into_iter().next());
            }
            (Query::Name(_), Ok(answer)) => self.named = Some(answer.elements),
        }
        self.next()
    }

    /// The text on the picture; no line when it could not be read.
    pub(crate) fn read(&mut self, lines: Vec<OcrLine>) -> Next {
        self.lines = Some(lines);
        self.next()
    }

    /// The pointing model's answer: where it saw the target, or `Ok(None)` when it says the
    /// target is not on the picture; an error when it gave no answer that reads.
    pub(crate) fn seen(&mut self, seen: Result<Option<Point>, ()>) -> Next {
        Next::Done(match seen {
            Ok(Some(at)) => match control_at(at, self.table.as_ref()) {
                // Beside a canvas a window has controls of its own.
                Some(other) if !label(other).is_empty() && !self.fits(other) => {
                    Err(Missed::Nothing {
                        closest: Vec::new(),
                        under: Some(other.clone()),
                        beside: None,
                    })
                }
                control => Ok(Found {
                    at,
                    how: How::Sight,
                    confidence: Confidence::Medium,
                    control: control.cloned(),
                    frame: None,
                    number: None,
                    pid: None,
                }),
            },
            // One that does not see it, or failed, takes nothing away: it is as if none were
            // configured.
            Ok(None) | Err(()) => return self.next(),
        })
    }

    /// The answer to [`Next::Choose`]: its place in [`Locating::several`]; `None` when it is none of
    /// them, nobody is sure or nobody answered.
    pub(crate) fn chosen(&mut self, which: Option<usize>) -> Next {
        Next::Done(Ok(match which.and_then(|k| self.several.get(k)) {
            Some(Fit::Control(control)) => Found {
                confidence: Confidence::Medium,
                ..Found::on(control, How::Chosen)
            },
            Some(Fit::Text(spot)) => self.written(spot),
            // As if nobody had been asked.
            None => return self.next(),
        }))
    }

    /// In the middle of the words the picture says there; a drag begins where the model says, if
    /// that is on them.
    fn written(&self, spot: &Spot) -> Found {
        let at = match self.want.drags && inside(&spot.rect, self.want.at) {
            true => self.want.at,
            false => centre(&spot.rect),
        };
        Found {
            at,
            how: How::Text,
            confidence: Confidence::Medium,
            control: control_at(at, self.table.as_ref()).cloned(),
            frame: None,
            number: None,
            pid: None,
        }
    }

    /// The window's controls, as far as they are known.
    pub(crate) fn window(&self) -> &[Element] {
        self.table.as_ref().map_or(&[], |table| &table.items)
    }

    /// Whether `found` is a control of the window in front. One that the shell found at a point is
    /// of whatever window is there: the user may see another app's beside the one in front.
    pub(crate) fn in_front(&self, found: &Found) -> bool {
        match found.how {
            How::Name | How::Chosen => true,
            How::Number | How::PointChecked => !self.looked,
            How::Text | How::Sight | How::PointOnly => false,
        }
    }

    fn complete(&self) -> bool {
        self.table.as_ref().is_some_and(|table| !table.truncated)
    }

    fn ask_shell(&self) -> bool {
        self.can.shell && !self.shell_failed
    }

    fn point_only(&self) -> Next {
        Next::Done(Ok(Found {
            at: self.want.at,
            how: How::PointOnly,
            confidence: Confidence::Low,
            control: self.under.clone().flatten(),
            frame: None,
            number: None,
            pid: None,
        }))
    }

    fn next(&mut self) -> Next {
        if let By::Number(number, control) = self.want.by.clone() {
            return self.numbered(number, control);
        }
        if self.under.is_none() {
            self.under = self
                .table
                .as_ref()
                .and_then(|table| table.at(self.want.at))
                .cloned()
                .map(Some);
        }
        match (&self.want.by, &self.can.away) {
            (By::Point, Some(away)) => Next::Done(Err(Missed::Away(away.clone()))),
            (By::Point, None) => self.point_only(),
            _ => self.by_its_name(),
        }
    }

    /// The question what is at the point, when it is not known and the shell can say.
    fn look(&self) -> Option<Next> {
        (self.under.is_none() && !self.looked && self.ask_shell())
            .then_some(Next::Shell(Query::Point(self.want.at)))
    }

    /// The control `number` stands for: the number is what finds it, the name checks it.
    fn numbered(&mut self, number: u32, control: Option<Meant>) -> Next {
        let gone = |away: &Option<Away>| match away {
            Some(away) => Missed::Away(away.clone()),
            None => Missed::Number(number, None),
        };
        let Some(meant) = control else {
            return Next::Done(Err(gone(&self.can.away)));
        };
        let (control, renamed) = (meant.element, meant.renamed);
        if meant.gone {
            let name = label(&control);
            let may_search = self.can.away.is_none() && self.can.window && self.ask_shell();
            return match &self.named {
                None if may_search && !words(&name).is_empty() && self.called(&control) => {
                    Next::Shell(Query::Name(name))
                }
                named => {
                    let mut named = named.iter().flatten();
                    Next::Done(match named.find(|one| is_there_again(one, &control)) {
                        Some(one) => Ok(Found {
                            number: Some(number),
                            ..Found::on(one, How::Name)
                        }),
                        None => Err(gone(&self.can.away)),
                    })
                }
            };
        }
        // A model that knew it by another name knows it now only when it writes the new one.
        let new_name = || norm(&label(&control)) == norm(&self.want.wanted);
        if !control.enabled || !self.called(&control) || renamed && !new_name() {
            return Next::Done(Err(Missed::Number(number, Some(control))));
        }
        let listed = self
            .table
            .as_ref()
            .is_some_and(|table| table.items.contains(&control));
        let found = |control: &Element| Found {
            number: Some(number),
            ..Found::on(control, How::Number)
        };
        if listed || control.out_of_sight {
            return Next::Done(Ok(found(&control)));
        }
        // A search found it beyond the table, or the controls could not be read this time.
        if let Some(look) = self.look() {
            return look;
        }
        match self.under.clone() {
            Some(Some(there)) if there.role == control.role && there.name == control.name => {
                Next::Done(Ok(found(&there)))
            }
            Some(_) => Next::Done(Err(gone(&self.can.away))),
            // Nothing can say: the gate compares the picture at the place it was last seen.
            None => Next::Done(Ok(Found {
                how: How::PointOnly,
                confidence: Confidence::Low,
                ..found(&control)
            })),
        }
    }

    /// Whether the name written with a number is the control's: its label, the label as the list
    /// cut it, either with the text around the control, or words of it that no other control there
    /// is called by. That text may be missing now, which a read short of time leaves out. One
    /// without a label is called by what it holds, all the list has of it: a file in the Finder, a
    /// search box; and an empty box by whatever the model sees it is for.
    fn called(&self, control: &Element) -> bool {
        let written = norm(&self.want.wanted);
        let own = label(control);
        let cut = self.want.wanted.strip_suffix('…');
        let is = |name: &str| {
            norm(name) == written || cut.is_some_and(|start| norm(name).starts_with(&norm(start)))
        };
        written.is_empty()
            || is(&own)
            || own.is_empty()
                && match control.value.as_deref().unwrap_or_default() {
                    // An empty box says nothing that a name for it could be wrong about.
                    "" => takes_text(control),
                    holds => is(holds),
                }
            || match &control.within {
                Some(_) => told_apart(control, &self.want.wanted).is_some(),
                None => and_more(&own, &self.want.wanted).next().is_some(),
            }
            || holds(&own, &self.want.wanted)
                && !self
                    .table
                    .iter()
                    .flat_map(|table| &table.items)
                    .any(|other| norm(&label(other)) == written)
    }

    /// The control at the point, when it is known, can be used and is called otherwise than the model
    /// wrote. In a text, or on a knob's way, the place itself has a name of the model's own.
    fn contradicts(&self) -> Option<&Element> {
        let there = self.under.as_ref()?.as_ref()?;
        let place = placed(there.role) && self.want.kinds.is_none();
        (usable(there) && !self.fits(there) && !place).then_some(there)
    }

    /// The controls of the window that are known.
    fn known(&self) -> impl Iterator<Item = &Element> {
        let table = self.table.iter().flat_map(|table| &table.items);
        table.chain(self.named.iter().flatten())
    }

    /// No control bears the name, and the point says otherwise, or there is none.
    fn nothing(&self) -> Next {
        Next::Done(Err(Missed::Nothing {
            closest: self.closest(&self.known().collect::<Vec<_>>()),
            under: self.under.clone().flatten(),
            beside: self.beside.clone().map(Box::new),
        }))
    }

    fn by_its_name(&mut self) -> Next {
        // 1. What the point is on.
        if !self.complete()
            && let Some(look) = self.look()
        {
            return look;
        }
        if let Some(Some(element)) = &self.under
            && self.fits(element)
            && !self.of_another_row(element)
        {
            let at = match self.want.drags || placed(element.role) {
                true => self.want.at,
                false => centre(&element.rect),
            };
            return Next::Done(Ok(Found::at(at, element, How::PointChecked)));
        }

        // 2. What bears the name.
        let pool: Vec<&Element> = match (&self.named, &self.table) {
            (Some(named), _) => named.iter().collect(),
            (None, Some(table)) => table.items.iter().collect(),
            (None, None) => Vec::new(),
        };
        match self.by_name(&pool) {
            // The table may have been cut before its row.
            Some(Err(_)) if self.row.is_some() && self.may_search() => {
                return Next::Shell(Query::Name(self.want.wanted.clone()));
            }
            Some(Ok(element)) => {
                let element = element.clone();
                return Next::Done(Ok(Found::on(&element, How::Name)));
            }
            Some(Err(several)) => {
                let asked = !self.several.is_empty();
                // Without a point it is looked for again after a scroll to it, and what the model
                // said then is no longer known.
                if self.can.choose && !asked && self.want.at != NOWHERE {
                    self.several = several.into_iter().cloned().map(Fit::Control).collect();
                    return Next::Choose;
                }
                let several = several.into_iter().map(named).collect();
                return Next::Done(Err(Missed::Several(several)));
            }
            None => {}
        }
        if self.may_search() {
            return Next::Shell(Query::Name(self.want.wanted.clone()));
        }

        // 3. Not found by its name.
        if let Some(away) = &self.can.away {
            return Next::Done(Err(Missed::Away(away.clone())));
        }
        if let Some(next) = self.by_the_text() {
            return next;
        }
        if self.contradicts().is_some() {
            return self.nothing();
        }
        if self.can.sight && !self.sight_asked {
            self.sight_asked = true;
            return Next::Sight;
        }
        if let Some(look) = self.look() {
            return look;
        }
        // Where a control was, or was to be, says nothing when others are there and it is not.
        let gone = !self.can.saw && self.known().any(usable);
        if self.contradicts().is_some() || self.want.at == NOWHERE || gone {
            return self.nothing();
        }
        self.point_only()
    }

    /// Whether the shell may be asked for the controls by their name, once: a name of no words (a
    /// kind alone, signs) would be borne by every control.
    fn may_search(&self) -> bool {
        self.named.is_none()
            && !self.complete()
            && self.ask_shell()
            && self.can.window
            && !words(&self.want.wanted).is_empty()
    }

    /// The text around the control at the model's point among `saw`, when it is of the name and it
    /// is what tells it from others there that are called as it is.
    fn row_of(&self, saw: &Elements) -> Option<String> {
        if !matches!(self.want.by, By::Name) {
            return None;
        }
        let meant = saw.at(self.want.at).filter(|there| self.fits(there))?;
        let mut alike = (saw.items.iter())
            .filter(|e| !std::ptr::eq(*e, meant))
            .filter(|e| e.role == meant.role && label(e) == label(meant))
            .peekable();
        let apart = alike.peek().is_some() && alike.all(|e| e.within != meant.within);
        meant.within.clone().filter(|_| apart)
    }

    /// Whether `element` is known to be in another row than the control the model saw.
    fn of_another_row(&self, element: &Element) -> bool {
        matches!((&self.row, &element.within), (Some(row), Some(within)) if row != within)
    }

    /// What the text on the picture says of the name, where it is looked at; `None` when it does
    /// not say it.
    fn by_the_text(&mut self) -> Option<Next> {
        let (at, names) = (self.want.at, [&*self.want.wanted, &*self.want.said]);
        if !self.can.text || !reading::says_something(names[0]) || at == NOWHERE {
            return None;
        }
        let Some(lines) = &self.lines else {
            return Some(Next::Read);
        };
        let mut spots = reading::find(lines, &names, at);
        // What a control is called and what is drawn on it may differ; that it is disabled counts
        // either way, and a part of what is written may be all that another one is called. What
        // is written beside a box is not the box.
        spots.retain(|spot| {
            let control = control_at(centre(&spot.rect), self.table.as_ref());
            let usable = control.is_none_or(|control| {
                let other = !label(control).is_empty() && !self.fits(control);
                control.enabled && !(spot.part && other)
            });
            usable && (!self.text_kind() || inside(&spot.rect, at))
        });
        if spots.is_empty() {
            return None;
        }
        let on: Vec<&Spot> = spots.iter().filter(|spot| inside(&spot.rect, at)).collect();
        if let ([spot], _) | (_, &[spot]) = (&spots[..], &on[..]) {
            return Some(Next::Done(Ok(self.written(spot))));
        }
        if self.can.choose && self.several.is_empty() {
            self.several = spots.into_iter().map(Fit::Text).collect();
            return Some(Next::Choose);
        }
        None
    }

    fn of_kind(&self, element: &Element) -> bool {
        self.want
            .kinds
            .as_ref()
            .is_none_or(|roles| roles.contains(&element.role))
    }

    fn text_kind(&self) -> bool {
        self.want.kinds.as_ref().is_some_and(|roles| {
            roles.contains(&ElementRole::TextField) || roles.contains(&ElementRole::TextArea)
        })
    }

    /// Whether `element` is the one the name means, the point aside: of its kind, and its label
    /// the name, alone or with the text around it, or for a box one that holds the name's words.
    fn fits(&self, element: &Element) -> bool {
        let whole = norm(&self.want.wanted);
        usable(element)
            && self.of_kind(element)
            && !whole.is_empty()
            && (norm(&label(element)) == whole
                || told_apart(element, &self.want.wanted).is_some()
                || (self.text_kind() && holds(&label(element), &self.want.wanted)))
    }

    /// The control the name stands for among `pool`, those that can be used: the one whose label
    /// is the name (less its kind), or whose label and the text around it are, or for a box, the
    /// one box whose label holds its words. It
    /// does not guess: a name more than one fits is an error, and the model's point counts only
    /// to tell two apart when it lies on one of them. Look-alikes never stand in for one another:
    /// "Reply" is not "Reply All", "Save" not "Save As". `None` when none fits.
    fn by_name<'a>(&self, pool: &[&'a Element]) -> Option<Result<&'a Element, Vec<&'a Element>>> {
        let usable: Vec<&Element> = pool.iter().copied().filter(|e| usable(e)).collect();
        let at = self.want.at;
        let one_of = |found: Vec<&'a Element>| match found.as_slice() {
            [one] if !self.of_another_row(one) => Ok(*one),
            _ => {
                let meant = |e: &&&Element| match &self.row {
                    Some(row) => e.within.as_ref() == Some(row),
                    None => inside(&e.rect, at),
                };
                let on: Vec<&&Element> = found.iter().filter(meant).collect();
                match on.as_slice() {
                    [one] => Ok(**one),
                    _ => Err(found),
                }
            }
        };
        let whole = norm(&self.want.wanted);
        let bearing: Vec<&Element> = usable
            .iter()
            .copied()
            .filter(|e| self.of_kind(e))
            .filter(|e| !whole.is_empty() && norm(&label(e)) == whole)
            .collect();
        if !bearing.is_empty() {
            // Without a kind, a name that controls of other kinds hold too is not this one's
            // alone: "Search" beside the box "Search or ask a question".
            if self.want.kinds.is_none() {
                let roles: Vec<ElementRole> = bearing.iter().map(|e| e.role).collect();
                let others: Vec<&Element> = usable
                    .iter()
                    .copied()
                    .filter(|e| !roles.contains(&e.role) && holds(&label(e), &self.want.wanted))
                    .collect();
                if !others.is_empty() {
                    return Some(Err(bearing.into_iter().chain(others).collect()));
                }
            }
            return Some(one_of(bearing));
        }
        let mut apart: Vec<(&Element, bool)> = usable
            .iter()
            .filter(|e| self.of_kind(e))
            .filter_map(|e| Some((*e, told_apart(e, &self.want.wanted)?)))
            .collect();
        // The whole text goes before words of it: "April" before "April 2025".
        if apart.iter().any(|(_, whole)| *whole) {
            apart.retain(|(_, whole)| *whole);
        }
        if !apart.is_empty() {
            return Some(one_of(apart.into_iter().map(|(e, _)| e).collect()));
        }
        if self.text_kind() {
            let boxes: Vec<&Element> = usable
                .iter()
                .copied()
                .filter(|e| self.of_kind(e))
                .filter(|e| holds(&label(e), &self.want.wanted))
                .collect();
            if !boxes.is_empty() {
                return Some(one_of(boxes));
            }
        }
        None
    }

    /// The labels that come closest to the name: those that share a word with it first, else
    /// those nearest the point; [`NAMES_TOLD`] at most.
    fn closest(&self, pool: &[&Element]) -> Vec<String> {
        let asked = words(&self.want.wanted);
        let at = self.want.at;
        let mut closest: Vec<(usize, f64, String)> = pool
            .iter()
            .filter(|e| usable(e))
            .map(|e| {
                let shared = words(&label(e))
                    .iter()
                    .filter(|word| asked.contains(word))
                    .count();
                (shared, distance(centre(&e.rect), at), label(e))
            })
            .collect();
        closest.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.total_cmp(&b.1)));
        if closest.first().is_some_and(|(shared, ..)| *shared > 0) {
            closest.retain(|(shared, ..)| *shared > 0);
        }
        let mut names: Vec<String> = Vec::new();
        for (_, _, name) in closest {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names.truncate(NAMES_TOLD);
        names
    }
}

/// The control at `at`, when the frame's table shows one.
pub(crate) fn control_at(at: Point, table: Option<&Elements>) -> Option<&Element> {
    table?.at(at)
}

/// What is at `at`, where a model says the target is, when it is not that: `known` is the control
/// the target was found to be, if any, and `said` what the action names, with `own` as in
/// [`Want::of`]. `None` when the point may be used.
pub(crate) fn elsewhere(
    known: Option<&Element>,
    said: &str,
    at: Point,
    table: Option<&Elements>,
    own: &BTreeMap<String, ControlWords>,
) -> Option<String> {
    let there = control_at(at, table);
    let Some(known) = known else {
        let want = Want::described(said, at, own);
        let (named_so, _) = Locating::start(want, None, None, Can::NOTHING);
        return there
            .filter(|there| !label(there).is_empty() && !named_so.fits(there))
            .map(|there| format!("the {}, not at `{said}`", named(there)));
    };
    let same = |one: &Element| one.role == known.role && one.name == known.name;
    // Of several alike it is the one at its place; the only one may have moved since.
    let alone = || table.is_some_and(|table| table.items.iter().filter(|e| same(e)).count() == 1);
    let on = there.is_none_or(same) && (inside(&known.rect, at) || there.is_some() && alone());
    (!on).then(|| {
        let there = there.map_or("another place".to_string(), |there| {
            format!("the {}", named(there))
        });
        format!("{there}, not at the {}", named(known))
    })
}

/// The point an action acts at; a drag's is where it begins.
pub(crate) fn point(action: &Action) -> Option<Point> {
    match action {
        Action::Click { at, .. }
        | Action::MouseDown { at, .. }
        | Action::MouseUp { at, .. }
        | Action::Scroll { at, .. }
        | Action::Drag { from: at, .. } => *at,
        Action::Move { to } => Some(*to),
        _ => None,
    }
}

/// Moves the action's point to `to`; a drag's end stays.
pub(crate) fn aim(action: &mut Action, to: Point) {
    match action {
        Action::Click { at: Some(at), .. }
        | Action::MouseDown { at: Some(at), .. }
        | Action::MouseUp { at: Some(at), .. }
        | Action::Scroll { at: Some(at), .. }
        | Action::Drag { from: Some(at), .. }
        | Action::Move { to: at } => *at = to,
        _ => {}
    }
}

pub(crate) fn centre(rect: &Rect) -> Point {
    [rect.x + rect.w / 2.0, rect.y + rect.h / 2.0]
}

pub(crate) fn inside(rect: &Rect, point: Point) -> bool {
    rect.holds(point)
}

fn distance(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Whether where in the control a click lands matters: a caret goes there, a knob.
fn placed(role: ElementRole) -> bool {
    matches!(
        role,
        ElementRole::TextArea | ElementRole::Slider | ElementRole::Stepper
    )
}

fn label(element: &Element) -> String {
    element
        .name
        .as_deref()
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// A control a click can use: enabled, with a name to be called by.
fn usable(element: &Element) -> bool {
    element.enabled && !label(element).is_empty()
}

/// As the model is told it: "text area `Search or ask a question`", with its number in the list
/// it was given: "button `Search` (#7)".
fn told_as(element: &Element, number: Option<u32>) -> String {
    let number = number.map_or(String::new(), |number| format!(" (#{number})"));
    let role = prompt::role_words(element.role);
    match (label(element).as_str(), &element.within) {
        ("", None) => format!("{role} without a name{number}"),
        (name, None) => format!("{role} `{name}`{number}"),
        (name, Some(within)) => format!("{role} `{}`{number}", format!("{name} — {within}").trim()),
    }
}

fn named(element: &Element) -> String {
    told_as(element, None)
}

/// Why the text of `type #5 "Search" TEXT` goes nowhere: control `number` takes none. A click on
/// a button leaves the keyboard where it was, and the text would go there.
pub(crate) fn no_text(number: u32, control: &Element) -> Option<String> {
    (!takes_text(control)).then(|| {
        format!(
            "#{number} is the {}, which takes no text. Name the box the text goes into.",
            named(control)
        )
    })
}

pub(crate) fn takes_text(control: &Element) -> bool {
    use ElementRole::*;
    match control.role {
        TextField | SearchField | TextArea | ComboBox | PasswordField => true,
        // A number box, and not two arrows alone ([`Element::value`]).
        Stepper => control.value.is_some(),
        _ => false,
    }
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn norm(text: &str) -> String {
    words(text).join(" ")
}

/// What `written` says after the name `name`, at each sign that may part the two: the dash of the
/// list, a comma, a bracket. A name that goes on in words is another's ("Reply All" where there
/// is a "Reply"), and so is one whose sign is inside a word ("Check-in" where there is a "Check").
fn and_more<'a>(name: &str, written: &'a str) -> impl Iterator<Item = &'a str> {
    let name = norm(name);
    written.char_indices().filter_map(move |(at, sign)| {
        let (before, after) = (&written[..at], &written[at + sign.len_utf8()..]);
        let in_word = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
        let parts = !sign.is_alphanumeric()
            && !sign.is_whitespace()
            && !(in_word(before.chars().next_back()) && in_word(after.chars().next()));
        let named = || match before.trim_end().strip_suffix('…') {
            Some(start) => name.starts_with(&norm(start)),
            None => norm(before) == name,
        };
        (parts && !words(after).is_empty() && named()).then_some(after)
    })
}

/// Whether `written` is the name of `element` and after it the text around it
/// ([`Element::within`]), as in "Report — April": `Some(true)` for the whole of that text,
/// `Some(false)` for words of it.
fn told_apart(element: &Element, written: &str) -> Option<bool> {
    let within = element.within.as_deref()?;
    and_more(&label(element), written)
        .filter(|more| holds(within, more))
        .map(|more| norm(more) == norm(within))
        .max()
}

/// Whether a search for `wanted` finds `element`: each of the words is in its name or in the
/// text around it, one at least in its name. The shell's search by name keeps the same rule
/// ([`ra_protocol::LocateQuery`]).
pub(crate) fn bears(element: &Element, wanted: &str) -> bool {
    let name = label(element);
    let both = format!("{name} {}", element.within.as_deref().unwrap_or_default());
    holds(&both, wanted) && words(wanted).iter().any(|word| holds(&name, word))
}

/// Whether `text` names the app `app`: by its whole name, or by the last word of it, as people
/// call Google Chrome.
pub(crate) fn mentions(text: &str, app: &str) -> bool {
    let words = words(app);
    let last = words.last().cloned().unwrap_or_default();
    !last.is_empty() && (holds(text, app) || holds(text, &last))
}

/// Whether `label` holds every word of `wanted`, each number among them as a word of its own:
/// "Invoice 123" is not in "Invoice 1234". Words written without spaces (Chinese) are looked
/// for inside the label.
pub(crate) fn holds(label: &str, wanted: &str) -> bool {
    let own = words(label);
    let lower = label.to_lowercase();
    words(wanted)
        .iter()
        .all(|word| own.contains(word) || (!word.is_ascii() && lower.contains(word.as_str())))
}
