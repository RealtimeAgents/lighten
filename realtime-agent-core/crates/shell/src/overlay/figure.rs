//! The figure: when it is there, how it is moved, and which part of its window takes clicks. What it looks
//! like, its bubbles and its balloon are its page's. The page is larger than the figure from the start, so
//! that nothing on it moves when a balloon or the bubbles come.

use ra_protocol::{Point, Rect};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::layout::{Layout, MARGIN, WIDTH};

/// When it is on the screen: the configuration's `avatar_shown`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shown {
    /// In its corner without a task, on the card with one.
    #[default]
    Always,
    /// While a task's line or its result is on the card.
    WhileRunning,
    /// Hidden, until the user brings it back.
    Never,
}

/// The window a system gives the figure's page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Window {
    /// As large as the page, and clear where nothing is drawn.
    Whole,
    /// As much of the page as is in use, and always on the display.
    Used,
}

/// Where the user put it: how far it is, with the card under it, from the right and the lower edge of what is
/// free of the display, in the page's lengths.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Put {
    pub right: f64,
    pub bottom: f64,
}

/// The side of it that its bubbles stand at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
}

/// What its page shows around it, in the page's lengths (`avatar.balloon`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Room {
    /// Over its head, for the balloon or a tall column of bubbles.
    pub height: f64,
    /// Beside it, for the bubbles if they stand at that side; 0 without them.
    pub left: f64,
    pub right: f64,
    /// Where the page has them.
    pub side: Side,
    /// The balloon and each bubble, for the clicks on them: a box with round corners, as x and y from the top
    /// left corner of the figure's own part, width, height and the corners' radius.
    pub spots: Vec<[f64; 5]>,
}

/// How large its page is.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Page {
    /// Of the figure's own part.
    pub width: f64,
    pub height: f64,
    /// The room at each side of that, and over its head: more than the balloon, the bubbles and what is
    /// written beside them take.
    pub side: f64,
    pub over: f64,
}

const TALL: f64 = 240.0;
const SIDE: f64 = 340.0;
const OVER: f64 = 320.0;

#[derive(Debug)]
pub struct Figure {
    pub shown: Shown,
    window: Option<Window>,
    height: f64,
    pub put: Put,
    pub over: f64,
    /// The room at its left and at its right.
    beside: [f64; 2],
    side: Side,
    spots: Vec<[f64; 5]>,
    /// Where the pointer and the figure were when the user began to move it.
    drag: Option<(Point, Put)>,
    takes_clicks: bool,
    /// What its page was told of the pointer.
    told: Option<(Point, bool)>,
}

impl Figure {
    pub fn new(set: &Value, put: &Value, window: Option<Window>) -> Self {
        let shown = Shown::deserialize(&set["avatar_shown"]).ok();
        // A plain `"avatar": false` counts too.
        let before = (set["avatar"] == false).then_some(Shown::Never);
        let corner = Put {
            right: MARGIN,
            bottom: MARGIN,
        };
        Self {
            shown: match window {
                Some(_) => shown.or(before).unwrap_or_default(),
                None => Shown::Never,
            },
            window,
            height: match set["avatar_size"].as_str() {
                Some("small") => 140.0,
                Some("large") => TALL,
                _ => 180.0,
            },
            put: Put::deserialize(put).unwrap_or(corner),
            over: 0.0,
            beside: [0.0; 2],
            side: Side::Left,
            spots: Vec::new(),
            drag: None,
            takes_clicks: false,
            told: None,
        }
    }

    /// As tall as it can be, whatever its size is set to.
    pub fn is_tall(&mut self) {
        self.height = TALL;
    }

    pub fn is_shown(&self, with_task: bool) -> bool {
        match self.shown {
            Shown::Always => true,
            Shown::WhileRunning => with_task,
            Shown::Never => false,
        }
    }

    pub fn hides(&mut self, hidden: bool) {
        self.shown = match hidden {
            true => Shown::Never,
            false => Shown::Always,
        };
    }

    /// How tall its own part is. Hidden it keeps its place, so that the card stays where it is.
    pub fn height(&self) -> f64 {
        if self.window.is_some() {
            self.height
        } else {
            0.0
        }
    }

    /// Its bubbles stand at its left, or at its right where the display has no room at its left. The page is
    /// told the side; until it has them there the window has no room for them.
    pub fn takes_room(&mut self, room: Room, layout: Option<&Layout>) {
        self.over = room.height.min(OVER);
        self.spots = room.spots;
        self.side = match layout {
            Some(layout) if room.left > 0.0 => {
                let left = layout.own.x - room.left * layout.place.scale;
                if left >= layout.place.free.x {
                    Side::Left
                } else {
                    Side::Right
                }
            }
            _ => room.side,
        };
        self.beside = match self.side {
            side if side != room.side => [0.0; 2],
            Side::Left => [room.left.min(SIDE), 0.0],
            Side::Right => [0.0, room.right.min(SIDE)],
        };
    }

    /// It with the room its page takes now, as far as the display has it.
    pub fn used(&self, layout: &Layout) -> Rect {
        let (own, free) = (&layout.own, &layout.place.free);
        let long = |length: f64| (length * layout.place.scale).round();
        let left = long(self.beside[0]).min(own.x - free.x).max(0.0);
        let right = long(self.beside[1]);
        let right = right.min(free.x + free.w - own.x - own.w).max(0.0);
        let over = long(self.over).min(own.y - free.y).max(0.0);
        Rect {
            x: own.x - left,
            y: own.y - over,
            w: left + own.w + right,
            h: over + own.h,
        }
    }

    fn window(&self, layout: &Layout) -> Rect {
        let own = &layout.own;
        let [side, over] = [SIDE, OVER].map(|length| (length * layout.place.scale).round());
        match self.window {
            Some(Window::Used) => self.used(layout),
            _ => Rect {
                x: own.x - side,
                y: own.y - over,
                w: own.w + 2.0 * side,
                h: own.h + over,
            },
        }
    }

    /// `layout`: none while it is off the screen.
    pub fn stands(&self, layout: Option<&Layout>, passes_clicks: bool) -> super::FigureStands {
        super::FigureStands {
            at: layout.map(|layout| self.window(layout)),
            own: layout.map(|layout| layout.own),
            passes_clicks,
            shown: self.shown,
            side: self.side,
            put: self.put,
            page: Page {
                width: WIDTH,
                height: self.height,
                side: SIDE,
                over: OVER,
            },
            // As a film's pictures while it is moved; else often enough for its eyes.
            looks_every_ms: layout.map(|_| if self.is_dragged() { 16 } else { 50 }),
        }
    }

    /// The user began to move it, from where it is seen.
    pub fn drags(&mut self, at: Point, layout: &Layout) {
        self.drag = Some((at, seen(layout)));
    }

    pub fn is_dragged(&self) -> bool {
        self.drag.is_some()
    }

    pub fn moved(&mut self, at: Point, scale: f64) {
        if let Some((from, put)) = self.drag {
            self.put = Put {
                right: put.right - (at[0] - from[0]) / scale,
                bottom: put.bottom - (at[1] - from[1]) / scale,
            };
        }
    }

    /// Its place is where it is seen, however far the pointer went.
    pub fn dropped(&mut self, layout: &Layout) {
        self.drag = None;
        self.put = seen(layout);
    }

    /// Whether `at` is on it or on something its page shows around it.
    pub fn is_under(&self, at: Point, layout: &Layout) -> bool {
        let inside = within(at, layout);
        layout.own.holds(at) || self.spots.iter().any(|spot| holds(spot, inside))
    }

    /// Whether its window takes clicks: not another way under a press, whose release must reach the window that
    /// the press went to.
    pub fn looks(&mut self, takes: bool, is_pressed: bool) -> bool {
        if !is_pressed {
            self.takes_clicks = takes;
        }
        self.takes_clicks
    }

    /// What its page does not know yet of the pointer.
    pub fn tells(&mut self, at: Point, is_on: bool, layout: &Layout) -> Option<(Point, bool)> {
        let now = (within(at, layout), is_on);
        (self.told.replace(now) != Some(now)).then_some(now)
    }
}

fn seen(layout: &Layout) -> Put {
    let (own, Rect { x, y, w, h }) = (&layout.own, layout.place.free);
    Put {
        right: (x + w - own.x - own.w) / layout.place.scale,
        bottom: (y + h - layout.bottom()) / layout.place.scale,
    }
}

/// In the page's lengths, from the top left corner of its own part.
fn within(at: Point, layout: &Layout) -> Point {
    let (own, scale) = (&layout.own, layout.place.scale);
    [(at[0] - own.x) / scale, (at[1] - own.y) / scale]
}

fn holds([left, top, w, h, corner]: &[f64; 5], [x, y]: Point) -> bool {
    // How far it is from the box whose corners are the middles of the round ones.
    let beyond = |at: f64, from: f64, long: f64| {
        let (low, high) = (from + corner, from + long - corner);
        (low - at).max(at - high).max(0.0)
    };
    beyond(x, *left, *w).hypot(beyond(y, *top, *h)) <= *corner
}
