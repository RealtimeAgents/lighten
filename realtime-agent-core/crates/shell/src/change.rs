//! What differs between a frame and the one before it, as rectangles of its image. The Mac's
//! `Capture/FrameChange.swift`, with the same sizes and limits, so that a model is told of
//! changes the same way on both.

use ra_protocol::{Changed, Rect};

use crate::place::{Pixels, Size};

/// The most rectangles a change holds. With more, the two that are closest become the one that
/// bounds both, until the rest fit: that says more changed than did, never less.
pub const MAX_RECTS: usize = 16;

/// The side of the square tiles a change is made of, in image pixels: less than the margin the
/// core keeps around an action's target.
const TILE: u32 = 16;

/// The most rectangles of changed tiles joined two by two; with more, the tiles are made twice
/// as large until there are no more than this.
const MAX_TILE_RECTS: usize = 64;

/// A picture of four bytes a pixel.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub size: Size,
    /// Row by row from the top, with nothing between the rows; blue, green, red and a byte that
    /// means nothing.
    pub bgrx: Vec<u8>,
}

impl Picture {
    pub fn new(size: Size) -> Self {
        let bytes = 4 * size[0] as usize * size[1] as usize;
        Self {
            size,
            bgrx: vec![0; bytes],
        }
    }

    fn row(&self, y: u32, rect: &Pixels) -> std::ops::Range<usize> {
        let start = 4 * (y as usize * self.size[0] as usize + rect.x as usize);
        start..start + 4 * rect.w as usize
    }

    fn differs(&self, other: &Self, rect: &Pixels) -> bool {
        (rect.y..rect.y + rect.h).any(|y| {
            let row = self.row(y, rect);
            self.bgrx[row.clone()] != other.bgrx[row]
        })
    }

    pub fn blacken(&mut self, rect: &Pixels) {
        for y in rect.y..rect.y + rect.h {
            let row = self.row(y, rect);
            self.bgrx[row].fill(0);
        }
    }

    /// A part of it, as a picture of its own.
    pub fn part(&self, rect: &Pixels) -> Self {
        let rows = rect.y..rect.y + rect.h;
        Self {
            size: [rect.w, rect.h],
            bgrx: rows
                .flat_map(|y| self.bgrx[self.row(y, rect)].iter().copied())
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameChange {
    Nothing,
    /// These rectangles of the image, and nothing outside them.
    Rects(Vec<Pixels>),
    /// Not known as rectangles: any part may differ.
    Everything,
}

impl FrameChange {
    /// The tiles in which two pictures of one size differ. Pixels are compared inside `redrawn`
    /// only, where the system said what was drawn anew.
    pub fn between(redrawn: &[Pixels], picture: &Picture, previous: &Picture) -> Self {
        let [width, height] = picture.size;
        let mut side = TILE;
        let (mut columns, mut rows) = (width.div_ceil(side), height.div_ceil(side));
        let mut changed = vec![false; (columns * rows) as usize];
        for rect in redrawn {
            for row in rect.y / side..=(rect.y + rect.h - 1) / side {
                for column in rect.x / side..=(rect.x + rect.w - 1) / side {
                    let tile = &mut changed[(row * columns + column) as usize];
                    if *tile {
                        continue;
                    }
                    let (left, top) = (rect.x.max(column * side), rect.y.max(row * side));
                    *tile = picture.differs(
                        previous,
                        &Pixels {
                            x: left,
                            y: top,
                            w: (rect.x + rect.w).min((column + 1) * side) - left,
                            h: (rect.y + rect.h).min((row + 1) * side) - top,
                        },
                    );
                }
            }
        }
        loop {
            if let Some(tiles) = joined_tiles(&changed, columns, rows) {
                let rects = tiles.into_iter().map(|tile| {
                    let (x, y) = (tile.x * side, tile.y * side);
                    Pixels {
                        x,
                        y,
                        w: (tile.w * side).min(width - x),
                        h: (tile.h * side).min(height - y),
                    }
                });
                let rects = combined(Vec::new(), rects);
                return match rects.is_empty() {
                    true => Self::Nothing,
                    false => Self::Rects(rects),
                };
            }
            let (wider, taller) = (columns.div_ceil(2), rows.div_ceil(2));
            let mut coarse = vec![false; (wider * taller) as usize];
            for row in 0..rows {
                for column in 0..columns {
                    if changed[(row * columns + column) as usize] {
                        coarse[(row / 2 * wider + column / 2) as usize] = true;
                    }
                }
            }
            (changed, columns, rows, side) = (coarse, wider, taller, side * 2);
        }
    }

    /// This change followed by `later`, as one.
    pub fn then(self, later: Self) -> Self {
        match (self, later) {
            (Self::Everything, _) | (_, Self::Everything) => Self::Everything,
            (Self::Nothing, other) | (other, Self::Nothing) => other,
            (Self::Rects(earlier), Self::Rects(added)) => Self::Rects(combined(earlier, added)),
        }
    }

    /// Whether it may have altered any pixel of `region`.
    pub fn touches(&self, region: &Pixels) -> bool {
        match self {
            Self::Nothing => false,
            Self::Rects(rects) => rects.iter().any(|rect| rect.touches(region)),
            Self::Everything => true,
        }
    }
}

impl From<&FrameChange> for Changed {
    fn from(change: &FrameChange) -> Self {
        match change {
            FrameChange::Nothing => Self::Nothing {},
            FrameChange::Rects(rects) => Self::Rects {
                rects: rects.iter().map(Pixels::rect).collect::<Vec<Rect>>(),
            },
            FrameChange::Everything => Self::Everything {},
        }
    }
}

/// In tiles: each run of changed tiles in a row, joined with the run of the same columns in the
/// row above. `None` when there are more than [`MAX_TILE_RECTS`].
fn joined_tiles(changed: &[bool], columns: u32, rows: u32) -> Option<Vec<Pixels>> {
    let (mut done, mut open) = (Vec::new(), Vec::<Pixels>::new());
    for row in 0..rows {
        let mut next = Vec::new();
        let mut column = 0;
        while column < columns {
            let on = |column| changed[(row * columns + column) as usize];
            if !on(column) {
                column += 1;
                continue;
            }
            let start = column;
            while column < columns && on(column) {
                column += 1;
            }
            let width = column - start;
            let above = open.iter().position(|run| run.x == start && run.w == width);
            next.push(match above {
                Some(above) => {
                    let mut run = open.swap_remove(above);
                    run.h += 1;
                    run
                }
                None => Pixels {
                    x: start,
                    y: row,
                    w: width,
                    h: 1,
                },
            });
        }
        done.append(&mut open);
        open = next;
        if done.len() + open.len() > MAX_TILE_RECTS {
            return None;
        }
    }
    done.append(&mut open);
    Some(done)
}

fn combined(earlier: Vec<Pixels>, added: impl IntoIterator<Item = Pixels>) -> Vec<Pixels> {
    let mut all = earlier;
    for rect in added {
        insert(rect, &mut all);
    }
    while all.len() > MAX_RECTS {
        // The pair whose bounds take in the fewest pixels that neither of the two held.
        let pairs = (0..all.len()).flat_map(|a| (a + 1..all.len()).map(move |b| (a, b)));
        let (a, b) = pairs
            .min_by_key(|(a, b)| {
                let (a, b) = (&all[*a], &all[*b]);
                a.joined(b).area() as i64 - a.area() as i64 - b.area() as i64
            })
            .expect("there are more than two");
        let joined = all[a].joined(&all[b]);
        all.remove(b);
        all.remove(a);
        insert(joined, &mut all);
    }
    all
}

/// Adds a rectangle unless one already there holds it, and drops those it holds.
fn insert(rect: Pixels, all: &mut Vec<Pixels>) {
    if !all.iter().any(|other| other.holds(&rect)) {
        all.retain(|other| !rect.holds(other));
        all.push(rect);
    }
}
