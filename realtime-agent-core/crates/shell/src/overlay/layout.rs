//! Where the card and the figure stand on a display, and with them the card's buttons, the text field and the
//! cursor's home. The figure stands on the card's top edge, or without the card where that would be; without the figure
//! the card stands where it stood with it.

use ra_protocol::{Point, Rect};

use super::figure::{Figure, Put};
use super::{Buttons, Place};

/// The card's width, which is the figure's too.
pub const WIDTH: f64 = 360.0;
/// The bar: one line, what is being done now, with the page's padding (realtime-agent-ui/src/card/card.css).
const BAR: f64 = 40.0;
/// As tall as something asked in words makes it, which is there whole.
const TALLEST: f64 = 480.0;
/// Between the two and the edges of the display, until the user puts them elsewhere.
pub const MARGIN: f64 = 12.0;
/// Stop's side, and the arrow's.
const BUTTON: f64 = 26.0;
/// From the card's top right corner to Stop's, where the page leaves it room.
const STOP_INSET: [f64; 2] = [10.0, 7.0];
/// Between the arrow and Stop (`.head` of card.css).
const BESIDE_STOP: f64 = 8.0;
/// Between the text field and the first button, on the card's line.
const BEFORE_BUTTON: f64 = 6.0;
/// The text field where it is not on the card, and between it and the figure.
const FIELD: [f64; 2] = [408.0, 40.0];
const BESIDE: f64 = 8.0;
/// Between the setup's window and the figure that comes in at its right: its bubbles and their names.
const NAMES: f64 = 125.0;

/// Where the setup's `window` goes on that display, and where the figure stands beside it: at its right, its feet
/// at the window's lower edge.
pub fn beside(window: &Rect, place: &Place) -> (Rect, Put) {
    let Place { free, scale, .. } = place;
    let after = (NAMES * scale).round() + (WIDTH * scale).round();
    let [edge, floor] = [free.x + free.w, free.y + free.h];
    let goes = Rect {
        x: window.x.min((edge - after - window.w).max(free.x)),
        ..*window
    };
    let put = Put {
        right: ((edge - goes.x - goes.w - after) / scale).max(0.0),
        bottom: ((floor - goes.y - goes.h) / scale).max(0.0),
    };
    (goes, put)
}

#[derive(Debug, Clone, Copy)]
pub struct Layout {
    pub place: Place,
    /// The figure's own part.
    pub own: Rect,
    /// The card's place when it is as wide as it can be.
    column: Rect,
    pub card: Rect,
}

impl Layout {
    /// `asked`: the width and the height the card's page has. `with_card`: the card is on the screen.
    /// Whatever is asked, and however far the user put them, both stay on the display.
    pub fn new(
        place: Place,
        figure: &Figure,
        asked: [f64; 2],
        with_card: bool,
        with_figure: bool,
    ) -> Self {
        let Place { free, scale, .. } = place;
        let long = |length: f64| (length * scale).round();
        let narrow = match asked[0] > 0.0 {
            true => long(asked[0].min(WIDTH)),
            false => long(WIDTH),
        };
        let (width, height) = (long(WIDTH), long(asked[1].clamp(BAR, TALLEST)));
        let under = if with_card { height } else { 0.0 };
        let tall = long(figure.height());
        // It goes down for the room over its head when it stands too high for that.
        let over = long(figure.over).min(free.h - under - tall).max(0.0);
        let [edge, floor] = [free.x + free.w, free.y + free.h];
        let right = edge - figure.put.right * scale;
        let right = right.max(free.x + width).min(edge).round();
        let bottom = floor - figure.put.bottom * scale;
        let bottom = bottom.min(floor).max(free.y + under + tall + over).round();
        let own = Rect {
            x: right - width,
            y: bottom - under - tall,
            w: width,
            h: tall,
        };
        let column = Rect {
            x: right - width,
            y: bottom - height,
            w: width,
            h: height,
        };
        // The idle line stands in the middle under the figure, and in the corner without it.
        let room = width - narrow;
        let card = Rect {
            x: column.x
                + if with_figure {
                    (room / 2.0).round()
                } else {
                    room
                },
            w: narrow,
            ..column
        };
        Self {
            place,
            own,
            column,
            card,
        }
    }

    fn long(&self, length: f64) -> f64 {
        (length * self.place.scale).round()
    }

    /// Of the card, and of the figure where no card is under it.
    pub fn bottom(&self) -> f64 {
        self.column.y + self.column.h
    }

    pub fn stop(&self) -> Rect {
        let card = &self.card;
        let [side, right, top] = [BUTTON, STOP_INSET[0], STOP_INSET[1]].map(|one| self.long(one));
        Rect {
            x: card.x + card.w - right - side,
            y: card.y + top,
            w: side,
            h: side,
        }
    }

    pub fn arrow(&self) -> Rect {
        let stop = self.stop();
        Rect {
            x: stop.x - self.long(BESIDE_STOP) - stop.w,
            ..stop
        }
    }

    /// The text field over the card's line, short of the first of its buttons. It is as wide as the card can
    /// be, also where the idle line is not.
    pub fn line(&self, buttons: &Buttons) -> Rect {
        let column = &self.column;
        let first = buttons.arrow.or(buttons.stop);
        let right = first.map_or(column.x + column.w, |first| {
            first.x - self.long(BEFORE_BUTTON)
        });
        Rect {
            w: right - column.x,
            h: self.long(BAR),
            ..*column
        }
    }

    /// The text field beside `what`: at its left and level with its middle, or over it where the display has
    /// no room there.
    pub fn beside(&self, what: &Rect) -> Rect {
        let free = &self.place.free;
        let [w, h, gap] = [FIELD[0], FIELD[1], BESIDE].map(|one| self.long(one));
        let mut at = [what.x - gap - w, (what.y + what.h / 2.0 - h / 2.0).round()];
        if at[0] < free.x {
            at = [(what.x + what.w / 2.0 - w / 2.0).round(), what.y - gap - h];
        }
        Rect {
            x: at[0].max(free.x).min(free.x + free.w - w),
            y: at[1].max(free.y).min(free.y + free.h - h),
            w,
            h,
        }
    }

    /// The middle of the figure's head, which its page puts near the top.
    pub fn head(&self) -> Point {
        let own = &self.own;
        [own.x + own.w / 2.0, own.y + own.h * 0.25]
    }

    pub fn top_of_card(&self) -> Point {
        [self.card.x + self.card.w / 2.0, self.card.y]
    }
}
