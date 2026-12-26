//! The overlay: the app's small windows over other programs while it works. The card, the figure that
//! stands on it, the blue cursor, and on the card its buttons and the task's text field: when each is there,
//! where it stands, whether clicks go through it, and what is an answer to the app and not the person
//! taking the machine back. One set of rules for every system.
//!
//! A shell says what happens ([`Overlay::tell`]), in whatever order it comes, and puts each window where
//! it stands then ([`Stands`]); it draws them, and serves their pages (docs/code/bridge.md). There is no
//! clock here: every call that goes by the time is given it, and [`Stands::until_us`] says when to look again
//! though nothing happened.
//!
//! Places are on the desktop that all displays share, y grows downward, in the units of the system: its
//! real pixels, or a Mac's points. Lengths are a page's, which the display's scale makes larger.

mod card;
mod cursor;
mod figure;
mod layout;

use ra_protocol::{LivePhase, Micros, Point, Rect};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use unicode_segmentation::UnicodeSegmentation;

pub use self::card::Seen;
use self::card::{Answers, Card};
use self::cursor::Cursor;
pub use self::cursor::Glow;
use self::figure::Figure;
pub use self::figure::{Page, Put, Room, Shown, Side, Window};
use self::layout::Layout;

/// What stays as it is for a session.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setup {
    /// The configuration's `appearance`: a value that is not there, or is none that Settings writes, is
    /// as usual.
    pub appearance: Value,
    /// Where the user put the figure, as [`FigureStands::put`] was when they let go of it; anything else
    /// is the corner.
    pub put: Value,
    /// The figure's window; none on a system without the figure.
    pub figure: Option<Window>,
    /// Without the bar this system shows the talk key's sign, Live's state and every text under its menu bar,
    /// and not on the card.
    pub column: bool,
    /// The longest time between the two presses of a double click.
    pub double_click_us: Micros,
    /// The frame of the setup's window, once that is done: the figure, if it is always on the screen, comes in
    /// beside it, tall whatever its size, and nothing else is there. None in a session.
    pub beside: Option<Rect>,
}

/// The display the agent works on, as the app's own windows stand on it.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    pub whole: Rect,
    /// What the taskbar, the panels, or the menu bar and the Dock leave.
    pub free: Rect,
    /// How much larger than their numbers the lengths of a page are.
    pub scale: f64,
}

/// What happens. The same told again changes nothing.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Happens {
    /// The agent works on this display, which stands like this now; none when it is gone.
    Display(Option<Place>),
    /// A step the core sent, of a task or of what is none.
    Step(Seen),
    Live(LivePhase),
    /// The talk key listens, or what the user said is being written down; or neither any more.
    Talk(bool),
    /// The card asks the user something before an action, or no longer.
    Question(bool),
    /// The card names the program that acts through MCP, or none.
    Driver(bool),
    /// The card's page is as large as this now (`card.size`): its width and its height.
    CardSize([f64; 2]),
    /// The figure's page takes this room around the figure (`avatar.balloon`).
    Room(Room),
    /// The user's × on the card.
    Closed,
    /// The last task's result is asked for again.
    Reopened,
    /// The user hides the figure, or brings it back.
    Hidden(bool),
    /// The user began to move the figure, with the pointer there; [`Overlay::pointer`] moves it.
    Dragged(Point),
    /// The text field opened, or closed.
    Field(bool),
}

/// How all of them stand.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Stands {
    pub card: CardStands,
    pub buttons: Buttons,
    /// A press on Stop stops what is at work, and not only the user's own words.
    pub stop_ends_work: bool,
    /// The text field, while it is open.
    pub field: Option<Field>,
    pub figure: FigureStands,
    pub cursor: CursorStands,
    /// Where the setup's window goes ([`Setup::beside`]): to the left, as far as the figure needs the room and
    /// the display has it. None while no figure comes in beside it.
    pub beside: Option<Rect>,
    /// When something of this changes though nothing happens.
    pub until_us: Option<Micros>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct CardStands {
    /// None while it is off the screen.
    pub at: Option<Rect>,
    /// Clicks go to the program under it, which the agent may be working in.
    pub passes_clicks: bool,
    /// The bar is there when no task runs too, on a line that opens the text field.
    pub has_bar: bool,
    /// The last task, also once its result is closed; what Live does while it talks is one too. A step of
    /// another number is no task's: it goes to the cursor's page alone.
    pub task: Option<u64>,
    /// That task's line or its result is on it.
    pub shows_task: bool,
    /// The talk key's sign is shown here, for the figure is not on the screen.
    pub shows_talk: bool,
    /// Live's state is shown here, for the figure is not always on the screen to wear its mark.
    pub shows_live: bool,
    /// The question before an action can be read: its keys count.
    pub question_is_seen: bool,
    /// A press on it is an answer, and not the person taking the machine back: to a paused task, or to a
    /// question about a policy, and after that for as long as the second press of a double click may take.
    pub takes_answers: bool,
}

/// The card's buttons that are windows of their own, over what its page draws there: they take clicks also while
/// those go through the card.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Buttons {
    /// None while there is nothing to stop.
    pub stop: Option<Rect>,
    /// It opens the task's steps, at the left of Stop: there while the task goes on. A press on it is not the
    /// person taking the machine back.
    pub arrow: Option<Rect>,
}

/// The task's text field.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Field {
    pub at: Rect,
    /// What is typed there is an answer to something that the agent asked in words.
    pub answers: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct FigureStands {
    /// Its window; none while it is off the screen.
    pub at: Option<Rect>,
    /// Its own part of the display, without what its page shows around it; none while it is off the screen.
    pub own: Option<Rect>,
    /// Clicks go through it wherever the pointer is.
    pub passes_clicks: bool,
    /// What the configuration keeps of its being there (`avatar_shown`).
    pub shown: Shown,
    /// Where its page has the bubbles from now on: the answer to `avatar.balloon`.
    pub side: Side,
    /// What the shell keeps once the user has let go of it.
    pub put: Put,
    pub page: Page,
    /// How often [`Overlay::pointer`] wants to be told, in milliseconds; none while it is off the screen.
    pub looks_every_ms: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct CursorStands {
    pub glow: Glow,
    /// Its window, over the whole display, while it is big.
    pub at: Option<Rect>,
    /// Where it came out, and goes back to: the figure's head, or the card's top edge without the figure.
    pub home: Option<Point>,
}

/// What the pointer's being there means for the figure.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Pointed {
    /// Its window takes clicks now. One lets clicks through or takes them as a whole, and this one is clear
    /// around what it shows: it takes them while the pointer is on that.
    pub takes_clicks: bool,
    /// What its page has to be told (`avatar.pointer`), when it does not know it yet: the pointer in the
    /// page's lengths, from the top left corner of the figure's own part, and whether it is on what takes
    /// clicks.
    pub told: Option<(Point, bool)>,
    /// The user moved it: [`Overlay::stands`] says where.
    pub moved: bool,
    /// They let go of it, and its place is to be kept.
    pub dropped: bool,
}

/// How wide the sheet is that asks before Live is turned on for the first time.
const SHEET: f64 = 440.0;

/// Where that sheet goes, for the height its page asks: in the middle of the display, a little above its
/// centre.
pub fn sheet(place: &Place, height: f64) -> Rect {
    let free = &place.free;
    let [w, h] = [SHEET, height].map(|length| (length * place.scale).round());
    Rect {
        x: free.x + ((free.w - w) / 2.0).round(),
        y: free.y + ((free.h - h) / 2.0 - free.h * 0.08).round().max(0.0),
        w,
        h,
    }
}

/// The most of a text that is shown at once.
const SHOWN: usize = 300;
/// Farther from the first press a second one is a click of its own.
const REACH: f64 = 10.0;

#[derive(Debug)]
pub struct Overlay {
    column: bool,
    double_click_us: Micros,
    place: Option<Place>,
    card: Card,
    answers: Answers,
    figure: Figure,
    cursor: Cursor,
    beside: Option<Beside>,
    live: LivePhase,
    talks: bool,
    field: Option<Opened>,
    /// The last press on the card itself.
    pressed: Option<(Point, Micros)>,
    /// The text that comes in pieces, with its id.
    line: (String, String),
}

/// The text field, as it was when it opened.
#[derive(Debug, Clone, Copy)]
struct Opened {
    /// Beside the figure, where it stays; else over the card's line, which it goes with.
    beside: Option<Rect>,
    answers: bool,
}

/// The setup's window: as it was, and where it goes on the display there is.
#[derive(Debug, Clone, Copy)]
struct Beside {
    window: Rect,
    goes: Option<Rect>,
}

impl Overlay {
    pub fn new(setup: &Setup) -> Self {
        let set = &setup.appearance;
        let is_on = |name: &str| set[name].as_bool().unwrap_or(true);
        let mut figure = Figure::new(set, &setup.put, setup.figure);
        let is_a_session = setup.beside.is_none();
        if !is_a_session {
            figure.is_tall();
        }
        Self {
            column: setup.column,
            double_click_us: setup.double_click_us,
            place: None,
            card: Card::new(is_on("card_idle") && is_a_session),
            answers: Answers::default(),
            figure,
            cursor: Cursor::new(is_on("cursor") && is_a_session),
            beside: setup.beside.map(|window| Beside { window, goes: None }),
            live: LivePhase::Off,
            talks: false,
            field: None,
            pressed: None,
            line: Default::default(),
        }
    }

    pub fn tell(&mut self, happens: Happens, now: Micros) -> Stands {
        let was_big = self.cursor.is_big();
        let mut is_elsewhere = false;
        match happens {
            Happens::Display(place) => {
                is_elsewhere = place != self.place;
                self.place = place;
                if let Some((beside, place)) = self.beside.as_mut().zip(place)
                    && is_elsewhere
                    && self.figure.is_shown(false)
                {
                    let (goes, put) = layout::beside(&beside.window, &place);
                    (beside.goes, self.figure.put) = (Some(goes), put);
                }
            }
            Happens::Step(step) => {
                self.card.take(&step);
                self.cursor.take(&step, now);
            }
            Happens::Live(live) => {
                self.live = live;
                let is_on = !matches!(live, LivePhase::Off | LivePhase::Error);
                self.cursor.live(is_on, now);
            }
            Happens::Talk(talks) => self.talks = talks,
            Happens::Question(asks) => self.card.asks = asks,
            Happens::Driver(names) => self.card.driver = names,
            Happens::CardSize(size) => self.card.size = size,
            Happens::Room(room) => {
                let layout = self.layout();
                self.figure.takes_room(room, layout.as_ref());
            }
            Happens::Closed => self.card.closed = true,
            Happens::Reopened => self.card.closed = false,
            Happens::Hidden(hidden) => self.figure.hides(hidden),
            Happens::Dragged(at) => {
                if let Some(layout) = self.layout() {
                    self.figure.drags(at, &layout);
                }
            }
            Happens::Field(true) => self.field = self.field.or_else(|| Some(self.opens())),
            Happens::Field(false) => self.field = None,
        }
        let asks = self.card.takes_answers();
        self.answers.stand(asks, now, self.double_click_us);
        // It goes back to where it came out, whatever moved meanwhile.
        if self.cursor.is_big() && (!was_big || is_elsewhere) {
            self.cursor.home = self.layout().map(|layout| self.home(&layout));
        }
        self.stands(now)
    }

    /// How they stand at this time, when nothing has happened.
    pub fn stands(&mut self, now: Micros) -> Stands {
        self.cursor.lands(now);
        self.answers.end(now);
        let layout = self.layout();
        let layout = layout.as_ref();
        let figure = layout.filter(|_| self.has_figure());
        let card = layout.filter(|_| self.card_is_shown());
        let stop = card.filter(|_| self.has_stop());
        let arrow = card.filter(|_| self.card.has_task_at_work());
        let buttons = Buttons {
            stop: stop.map(Layout::stop),
            arrow: arrow.map(Layout::arrow),
        };
        let field = self.field.as_ref().zip(layout);
        let has_display = layout.is_some();
        Stands {
            card: CardStands {
                at: card.map(|layout| layout.card),
                passes_clicks: self.card.passes_clicks(),
                has_bar: self.card.has_bar,
                task: self.card.task(),
                shows_task: self.card.shows_task(),
                shows_talk: !self.has_figure(),
                shows_live: self.shows_live(),
                question_is_seen: has_display && self.card.question_is_seen(),
                takes_answers: self.answers.are_open(),
            },
            buttons,
            stop_ends_work: self.is_at_work() || !self.listens(),
            field: field.map(|(opened, layout)| Field {
                at: opened.beside.unwrap_or_else(|| layout.line(&buttons)),
                answers: opened.answers,
            }),
            figure: self.figure.stands(figure, self.passes_figure()),
            cursor: CursorStands {
                glow: self.cursor.glow(),
                at: self
                    .place
                    .filter(|_| self.cursor.glow() == Glow::Big)
                    .map(|place| place.whole),
                home: self.cursor.home,
            },
            beside: self.beside.and_then(|beside| beside.goes),
            until_us: self
                .cursor
                .until()
                .into_iter()
                .chain(self.answers.until())
                .min(),
        }
    }

    /// The pointer is there; `is_pressed`: a button of the mouse is down.
    pub fn pointer(&mut self, at: Point, is_pressed: bool) -> Pointed {
        let layout = self.layout();
        let mut pointed = Pointed::default();
        if let Some(layout) = &layout
            && self.figure.is_dragged()
        {
            let before = self.figure.put;
            self.figure.moved(at, layout.place.scale);
            if !is_pressed && let Some(layout) = self.layout() {
                self.figure.dropped(&layout);
                pointed.dropped = true;
            }
            pointed.moved = self.figure.put != before;
        }
        let layout = if pointed.moved { self.layout() } else { layout };
        if let Some(layout) = layout.filter(|_| self.has_figure()) {
            let is_on = !self.passes_figure() && self.figure.is_under(at, &layout);
            pointed.takes_clicks = self.figure.looks(is_on, is_pressed);
            pointed.told = self.figure.tells(at, is_on, &layout);
        }
        pointed
    }

    /// The mouse went down there, on the card or on Stop. False for one that is not meant for Stop: a task goes
    /// on with the first press of a double click on Continue, and the second finds Stop where that was.
    pub fn press(&mut self, at: Point, now: Micros) -> bool {
        let Some(layout) = self.layout().filter(|_| self.card_is_shown()) else {
            return true;
        };
        if self.has_stop() && layout.stop().holds(at) {
            let follows = self.pressed.is_some_and(|(first, then)| {
                let far = (at[0] - first[0]).hypot(at[1] - first[1]);
                now.saturating_sub(then) <= self.double_click_us
                    && far <= REACH * layout.place.scale
            });
            return !follows;
        }
        if layout.card.holds(at) {
            self.pressed = Some((at, now));
        }
        true
    }

    /// Whether a click there is the figure's now: on it or on what its page shows around it, while it takes
    /// clicks.
    pub fn takes(&self, at: Point) -> bool {
        let layout = self.layout().filter(|_| self.has_figure());
        !self.passes_figure() && layout.is_some_and(|layout| self.figure.is_under(at, &layout))
    }

    /// What the card's line says now that this text, or with `more` this piece of it, came under this id: all
    /// of a short one; of a long one its end, since that is the part still being written, from a whole word
    /// on where there is one. None for what a task's steps carry to the card already: a piece of a model's
    /// reply (`r1`, `r2`, …) and the words at a task's end (`core-end-4`). On a system with a column and
    /// without the bar it is the column's line, which has them all.
    pub fn line(&mut self, id: &str, text: &str, more: bool) -> Option<String> {
        let number = id.strip_prefix('r').unwrap_or_default();
        let is_reply = !number.is_empty() && number.bytes().all(|one| one.is_ascii_digit());
        let is_a_steps = is_reply || id.starts_with("core-end-");
        if is_a_steps && (self.card.has_bar || !self.column) {
            return None;
        }
        if !more || self.line.0 != id {
            self.line = (id.into(), String::new());
        }
        self.line.1.push_str(text);
        Some(shortened(&self.line.1))
    }

    fn layout(&self) -> Option<Layout> {
        let place = self.place?;
        let under = self.card_is_shown();
        let figure = &self.figure;
        Some(Layout::new(
            place,
            figure,
            self.card.size,
            under,
            self.has_figure(),
        ))
    }

    /// The figure is on the screen, but for a display.
    fn has_figure(&self) -> bool {
        self.figure.is_shown(self.card.shows_task())
    }

    fn shows_live(&self) -> bool {
        self.figure.shown != Shown::Always
    }

    /// The user must see that Live is on, and why it stopped, where the figure does not wear its mark and
    /// nothing else shows it.
    fn card_is_shown(&self) -> bool {
        let live = self.live != LivePhase::Off && self.shows_live() && !self.column;
        self.card.is_shown() || live
    }

    /// The talk key's sign is on the card.
    fn listens(&self) -> bool {
        self.talks && !self.has_figure() && (self.card.has_bar || !self.column)
    }

    /// There is work to stop: a task that is not over, or a program that acts through MCP.
    fn is_at_work(&self) -> bool {
        self.card.has_task_at_work() || self.card_is_shown() && self.card.driver
    }

    /// It stands in one place whatever there is to stop, the user's own words too.
    fn has_stop(&self) -> bool {
        self.card_is_shown() && (self.is_at_work() || self.listens())
    }

    /// While a task runs, or an action of Live's is on its way, a click may be for what is under the figure.
    /// Not while the user is listened to: a click on its Talk bubble sends what was said.
    fn passes_figure(&self) -> bool {
        (self.card.is_running() || self.live == LivePhase::Acting) && !self.talks
    }

    /// Where the text field opens: without the bar beside the figure, which opened it, and else over the
    /// card's line, or where that would be.
    fn opens(&self) -> Opened {
        let beside = self.has_figure() && !self.card.has_bar;
        let layout = self.layout().filter(|_| beside);
        Opened {
            beside: layout.map(|layout| layout.beside(&self.figure.used(&layout))),
            answers: self.card.asks_in_words(),
        }
    }

    fn home(&self, layout: &Layout) -> Point {
        match self.has_figure() {
            true => layout.head(),
            false => layout.top_of_card(),
        }
    }
}

fn shortened(text: &str) -> String {
    let all: Vec<&str> = text.graphemes(true).collect();
    if all.len() <= SHOWN {
        return text.into();
    }
    let end = &all[all.len() + 1 - SHOWN..];
    let space = end
        .iter()
        .position(|one| one.chars().all(char::is_whitespace));
    format!("…{}", end[space.map_or(0, |space| space + 1)..].concat())
}
