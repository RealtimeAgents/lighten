//! Where the screen has changed lately, to tell a change in a new place from one in a place that
//! keeps changing: a video, a ticker, an app still drawing what an action set off.

use std::time::Duration;

use ra_protocol::{Changed, Frame, Rect};
use tokio::time::Instant;

/// The side of the square tiles the image is cut into, in image pixels. The shell finds changes
/// in tiles of this size, so its rectangles cover whole tiles.
const TILE: f64 = 16.0;

/// A place that changed this recently is still changing. An app still answering an action draws
/// again within a second or so of the screen settling (settling waits for 300 ms without a
/// change), and a video, a ticker or a spinner changes with every frame or every second; a dialog
/// drawn over where the agent worked a few seconds ago is new.
const RECENT: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(in crate::session) struct Changes {
    image: [u32; 2],
    columns: usize,
    rows: usize,
    /// When each tile last changed, row by row.
    last: Vec<Option<Instant>>,
    /// Since when each tile has kept changing with none of our actions under way as it began.
    began: Vec<Option<Instant>>,
    /// The tiles that kept changing by themselves when a reply last began to act
    /// ([`Changes::acted`]), and those next to them.
    by_itself: Vec<bool>,
    /// The tiles of which the model was told that they keep changing by themselves
    /// ([`Changes::tell`]).
    told: Vec<bool>,
    /// The tiles that changed since the last key frame ([`Changes::keyed`]), and how many.
    moved: Vec<bool>,
    moved_tiles: usize,
    unknown: Option<Instant>,
    /// When the newest frame that showed a change came, and one in a place that had not changed for
    /// [`RECENT`].
    changed: Option<Instant>,
    new: Option<Instant>,
}

impl Changes {
    /// Notes where `frame` changed, and returns the share of the image that changed in places
    /// that had not changed for [`RECENT`]. A frame whose changes are not known as rectangles
    /// (the first, the first after a capture gap) counts as no change: it says the shell lost
    /// track, not that the screen changed. `ours`: an action of ours is under way, and what begins
    /// to change is taken to be its doing.
    pub(in crate::session) fn note(&mut self, frame: &Frame, at: Instant, ours: bool) -> f64 {
        let image = frame.geometry.image;
        if image != self.image {
            self.image = image;
            self.columns = (f64::from(image[0]) / TILE).ceil() as usize;
            self.rows = (f64::from(image[1]) / TILE).ceil() as usize;
            self.last = vec![None; self.columns * self.rows];
            self.began = vec![None; self.columns * self.rows];
            self.by_itself = vec![false; self.columns * self.rows];
            self.told = vec![false; self.columns * self.rows];
            self.moved = vec![false; self.columns * self.rows];
            self.moved_tiles = 0;
        }
        if matches!(frame.changed, Changed::Everything {}) {
            (self.unknown, self.new) = (Some(at), Some(at));
        }
        if !matches!(frame.changed, Changed::Nothing {}) {
            self.changed = Some(at);
        }
        let Changed::Rects { rects } = &frame.changed else {
            return 0.0;
        };
        // Cut to the image: a float-to-int cast saturates, so a rectangle reaching past the left
        // or top edge starts at 0.
        let tiles = |start: f64, length: f64, count: usize| {
            let first = (start / TILE).floor() as usize;
            let end = ((start + length) / TILE).ceil() as usize;
            first.min(count)..end.min(count)
        };
        let mut fresh = 0;
        for rect in rects {
            for row in tiles(rect.y, rect.h, self.rows) {
                for column in tiles(rect.x, rect.w, self.columns) {
                    let at_tile = row * self.columns + column;
                    let tile = &mut self.last[at_tile];
                    let began = &mut self.began[at_tile];
                    if tile.is_none_or(|when| at - when > RECENT) {
                        fresh += 1;
                        *began = None;
                    }
                    *tile = Some(at);
                    if !ours {
                        began.get_or_insert(at);
                    }
                    if !self.moved[at_tile] {
                        self.moved[at_tile] = true;
                        self.moved_tiles += 1;
                    }
                }
            }
        }
        if fresh > 0 {
            self.new = Some(at);
        }
        fresh as f64 / self.last.len() as f64
    }

    /// A small change while the model was composing its watch, even if the last frame
    /// was a heartbeat. Reuse the tile history rather than retaining extra screenshots.
    pub(in crate::session) fn changed_after(&self, region: Rect, since: Instant) -> bool {
        self.unknown.is_some_and(|at| at > since)
            || (self.within(region)).any(|at| self.last[at].is_some_and(|last| last > since))
    }

    /// The tiles of `region`.
    fn within(&self, region: Rect) -> impl Iterator<Item = usize> + use<> {
        let rows = (region.y / TILE) as usize
            ..(((region.y + region.h) / TILE).ceil() as usize).min(self.rows);
        let cols = (region.x / TILE) as usize
            ..(((region.x + region.w) / TILE).ceil() as usize).min(self.columns);
        let columns = self.columns;
        rows.flat_map(move |row| cols.clone().map(move |col| row * columns + col))
    }

    /// The tile `at` and those next to it: not all of a clock's tiles change with each second.
    fn around(&self, at: usize) -> impl Iterator<Item = usize> + use<> {
        let (row, column, columns) = (at / self.columns, at % self.columns, self.columns);
        let rows = row.saturating_sub(1)..(row + 2).min(self.rows);
        let cols = column.saturating_sub(1)..(column + 2).min(self.columns);
        rows.flat_map(move |row| cols.clone().map(move |col| row * columns + col))
    }

    /// Whether the tile `at` has kept changing by itself up to `now`.
    fn goes_on(&self, at: usize, now: Instant) -> bool {
        self.last[at].is_some_and(|last| now - last <= RECENT)
            && self.began[at].is_some_and(|began| now - began >= RECENT)
    }

    /// The model is woken by a change in `region`: what keeps changing there by itself is no news
    /// to it any more ([`Changes::news`]). Returns whether it has to be told so: it was not before,
    /// of any part of the region.
    pub(in crate::session) fn tell(&mut self, region: Rect, now: Instant) -> bool {
        let knew = self.within(region).any(|at| self.told[at]);
        let mut keeps = false;
        for at in self.within(region) {
            if self.goes_on(at, now) {
                (self.told[at], keeps) = (true, true);
            }
        }
        keeps && !knew
    }

    /// Whether anything in `region` that changed after `since` is news to the model: any change is,
    /// but for one at a place that keeps changing by itself, of which it was told. There and right
    /// beside it a change is news once it has come to rest, as a control, a message or the end of a
    /// countdown does within [`RECENT`]; what changes again before that is the same going on. So
    /// whatever comes to stand in the region is told, if a little late.
    pub(in crate::session) fn news(&self, region: Rect, since: Instant, now: Instant) -> bool {
        let is_news = |at: usize| {
            let Some(last) = self.last[at].filter(|last| *last > since) else {
                return false;
            };
            let known = |near: usize| self.told[near] && self.goes_on(near, now);
            now - last > RECENT || !self.around(at).any(known)
        };
        self.unknown.is_some_and(|at| at > since) || self.within(region).any(is_news)
    }

    /// When a frame last showed something changed, or the shell lost track of what did.
    pub(in crate::session) fn last_change(&self) -> Option<Instant> {
        self.changed
    }

    /// The same of a change in a place that does not keep changing.
    pub(in crate::session) fn last_new(&self) -> Option<Instant> {
        self.new
    }

    /// A reply begins to act: what has kept changing by itself up to now goes on without it. The
    /// tiles next to such a place count with it, as not all of a clock's change with each second.
    pub(in crate::session) fn acted(&mut self, now: Instant) {
        self.by_itself.fill(false);
        for at in 0..self.last.len() {
            if self.goes_on(at, now) {
                for near in self.around(at) {
                    self.by_itself[near] = true;
                }
            }
        }
    }

    /// A new task begins: nothing has acted in it, and its model was told of nothing.
    pub(in crate::session) fn not_acted(&mut self) {
        self.by_itself.fill(false);
        self.told.fill(false);
    }

    /// The last change that was not in a place that kept changing by itself before the last
    /// reply that acted ([`Changes::acted`]).
    pub(in crate::session) fn last_change_since_acted(&self) -> Option<Instant> {
        let tiles = self.last.iter().zip(&self.by_itself);
        let other = tiles.filter(|(_, by_itself)| !**by_itself);
        other
            .filter_map(|(last, _)| *last)
            .chain(self.unknown)
            .max()
    }

    /// The share of the image that changed since the last key frame: an upper bound of how much
    /// the newest frame differs from it, as a place that changed and changed back counts too.
    pub(super) fn since_key(&self) -> f64 {
        self.moved_tiles as f64 / self.moved.len() as f64
    }

    /// The newest frame is a key frame: what changes is counted from it on.
    pub(super) fn keyed(&mut self) {
        self.moved.fill(false);
        self.moved_tiles = 0;
    }
}
