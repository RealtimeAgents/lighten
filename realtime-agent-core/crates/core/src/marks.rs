//! Set-of-mark: the controls' numbers drawn on the picture a model is shown.

use bytes::Bytes;
use ra_protocol::Rect;

use crate::sheet::{GLYPH_H, GLYPH_W, Picture};

/// A label's digits have a dot of the font for this many pixels of the picture's width, and two
/// pixels to a dot at least: 14 pixels high on a picture 1024 wide.
const WIDTH_PER_DOT: u32 = 512;
/// Around the digits: a line of the ink's colour, and one of the label's own.
const EDGE: u32 = 2;
const PAPER: [u8; 3] = [255, 221, 51];
const INK: [u8; 3] = [0, 0, 0];
/// Two neighbouring pixels whose colours are further apart than this, over the three channels
/// together, are the edge of something drawn: a letter, an icon, a line.
const EDGE_OF_SOMETHING: u32 = 90;
/// What a hidden edge counts, against a hidden pixel of another control: a letter is mostly the
/// space around its strokes, and a hidden letter is worse than a label that reaches a little
/// over the next control.
const EDGE_COSTS: f64 = 12.0;
/// A label this close to another control, in pixels, seems to be that one's as well.
const CLOSE: f64 = 3.0;

/// One number to draw, at its control.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Mark {
    pub(crate) number: u32,
    /// The control's place, in the picture's pixels.
    pub(crate) rect: Rect,
}

/// Where a number is drawn, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Label {
    pub(crate) number: u32,
    pub(crate) left: u32,
    pub(crate) top: u32,
    pub(crate) w: u32,
    pub(crate) h: u32,
    pub(crate) text_left: u32,
    pub(crate) text_top: u32,
    /// The pixels to a dot of the font.
    pub(crate) dot: u32,
}

/// The picture with `marks` drawn on it, as a JPEG of the same size; `None` when it does not
/// decode. The marks come the most important first: where there is no room for all, the last
/// are left out.
pub(crate) fn draw(jpeg: &Bytes, marks: &[Mark]) -> Option<Bytes> {
    let mut picture = Picture::decode(jpeg)?;
    for label in place(&picture, marks) {
        picture.fill(label.left, label.top, label.w, label.h, INK);
        picture.fill(
            label.left + 1,
            label.top + 1,
            label.w - 2,
            label.h - 2,
            PAPER,
        );
        picture.text(
            &label.number.to_string(),
            label.text_left,
            label.text_top,
            label.dot,
            INK,
        );
    }
    picture.encode()
}

/// Where each number goes: at its control's corner or edge, on no other number. Of those places,
/// the one that hides the least of what is drawn there and of other controls, which would seem
/// to be the one numbered. A control outside the picture gets none, nor one without a place left.
pub(crate) fn place(picture: &Picture, marks: &[Mark]) -> Vec<Label> {
    let dot = (picture.width / WIDTH_PER_DOT).max(2);
    let h = GLYPH_H * dot + 2 * EDGE;
    let mut placed: Vec<Label> = Vec::with_capacity(marks.len());
    for mark in marks {
        let Some(on) = within(mark.rect, picture) else {
            continue;
        };
        let digits = mark.number.to_string().len() as u32;
        // The font's letters have a dot of space after each, the last one's not needed.
        let w = (digits * (GLYPH_W + 1) - 1) * dot + 2 * EDGE;
        let best = places(on, f64::from(w), f64::from(h))
            .into_iter()
            .enumerate()
            .filter(|(_, at)| {
                at.x >= 0.0
                    && at.y >= 0.0
                    && at.x + at.w <= f64::from(picture.width)
                    && at.y + at.h <= f64::from(picture.height)
                    && placed
                        .iter()
                        .all(|label| shared(*at, label.covers()) == 0.0)
            })
            .map(|(order, at)| (cost(picture, marks, mark, at) + order as f64, at))
            .min_by(|(a, _), (b, _)| a.total_cmp(b));
        if let Some((_, at)) = best {
            let (left, top) = (at.x as u32, at.y as u32);
            placed.push(Label {
                number: mark.number,
                left,
                top,
                w,
                h,
                text_left: left + EDGE,
                text_top: top + EDGE,
                dot,
            });
        }
    }
    placed
}

impl Label {
    fn covers(&self) -> Rect {
        Rect {
            x: f64::from(self.left),
            y: f64::from(self.top),
            w: f64::from(self.w),
            h: f64::from(self.h),
        }
    }
}

/// The places for a label of `w` by `h` at the control `on`, the preferred first: above it and
/// beside it, below it, on its corners, then inside it.
fn places(on: Rect, w: f64, h: f64) -> [Rect; 18] {
    let (left, top) = (on.x, on.y);
    let (right, bottom) = (on.x + on.w, on.y + on.h);
    let middle = (top + (on.h - h) / 2.0).round();
    // On a corner, half of the label lies outside each way.
    let (half_w, half_h) = ((w / 2.0).round(), (h / 2.0).round());
    [
        (left, top - h),
        (left - w, top),
        (left - w, middle),
        (right - w, top - h),
        (right, top),
        (right, middle),
        (left, bottom),
        (right - w, bottom),
        (left - half_w, top - half_h),
        (right - half_w, top - half_h),
        (right - half_w, bottom - half_h),
        (left - half_w, bottom - half_h),
        (left, top),
        (right - w, top),
        (right - w, middle),
        (right - w, bottom - h),
        (left, bottom - h),
        ((left + (on.w - w) / 2.0).round(), middle),
    ]
    .map(|(x, y)| Rect { x, y, w, h })
}

/// What a label at `at` would hide of what is drawn there, and of other controls.
fn cost(picture: &Picture, marks: &[Mark], mark: &Mark, at: Rect) -> f64 {
    let near = Rect {
        x: at.x - CLOSE,
        y: at.y - CLOSE,
        w: at.w + 2.0 * CLOSE,
        h: at.h + 2.0 * CLOSE,
    };
    let others: f64 = marks
        .iter()
        // A control that holds this one, such as a table a row is in, is under it anyway.
        .filter(|other| other.number != mark.number && !holds(other.rect, mark.rect))
        .map(|other| shared(near, other.rect))
        .sum();
    EDGE_COSTS * f64::from(edges(picture, at)) + others
}

/// How many pixels under `at` differ much from the next one on the right.
fn edges(picture: &Picture, at: Rect) -> u32 {
    let (left, width) = (at.x as usize, at.w as usize);
    let mut count = 0;
    for y in at.y as usize..(at.y + at.h) as usize {
        let start = (y * picture.width as usize + left) * 3;
        let row = picture.rgb[start..start + width * 3].as_chunks::<3>().0;
        count += row
            .windows(2)
            .filter(|pair| {
                let apart: u32 = pair[0]
                    .iter()
                    .zip(&pair[1])
                    .map(|(a, b)| u32::from(a.abs_diff(*b)))
                    .sum();
                apart > EDGE_OF_SOMETHING
            })
            .count() as u32;
    }
    count
}

/// The part of `rect` that lies in the picture, on whole pixels.
fn within(rect: Rect, picture: &Picture) -> Option<Rect> {
    let x = rect.x.max(0.0).round();
    let y = rect.y.max(0.0).round();
    let right = (rect.x + rect.w).min(f64::from(picture.width)).round();
    let bottom = (rect.y + rect.h).min(f64::from(picture.height)).round();
    (right > x && bottom > y).then_some(Rect {
        x,
        y,
        w: right - x,
        h: bottom - y,
    })
}

/// The pixels two rectangles share.
fn shared(a: Rect, b: Rect) -> f64 {
    let w = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
    let h = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
    w.max(0.0) * h.max(0.0)
}

fn holds(outer: Rect, inner: Rect) -> bool {
    outer.x <= inner.x
        && outer.y <= inner.y
        && outer.x + outer.w >= inner.x + inner.w
        && outer.y + outer.h >= inner.y + inner.h
}
