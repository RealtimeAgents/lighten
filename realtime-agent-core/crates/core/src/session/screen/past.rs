//! The frames of the last seconds: what the screen showed just before an action, and where it
//! was changing by itself then, to tell what is new since the action from what went on anyway.

use std::collections::VecDeque;

use bytes::Bytes;
use ra_protocol::{Changed, Frame, Frontmost, Micros, Point, Rect};

use crate::sheet::Picture;

/// How long a frame is kept: longer than an action takes, and the second before it.
const KEPT_US: Micros = 5_000_000;
/// What changed within this long before an action, and not after another of ours, may change by
/// itself: a video, a ticker, a blinking caret.
const BY_ITSELF_US: Micros = 1_000_000;
/// It does when it had changed before that too, so long apart and no longer: a caret blinks every
/// 0.53 s, and a window has opened in less. What changed once was somebody's doing, and a click
/// right after a window opened may well be what changed it again.
const AGAIN_US: std::ops::RangeInclusive<Micros> = 400_000..=2_000_000;
/// How far, in image pixels, a change may stray from a place that was changing already.
const SLACK: f64 = 2.0;

/// The patch compared around a point and how much of it may differ: the gate's numbers for its
/// check before an action (ra-gate, picture.rs).
const PATCH: [f64; 2] = [240.0, 108.0];
const SAME_PIXEL: u32 = 84;
const MAY_DIFFER: f64 = 0.003;

pub(in crate::session) struct Shown {
    captured_us: Micros,
    pub(in crate::session) front: Option<Frontmost>,
    changed: Changed,
    jpeg: Bytes,
}

impl Shown {
    pub(in crate::session) fn jpeg(&self) -> &Bytes {
        &self.jpeg
    }
}

#[derive(Default)]
pub(in crate::session) struct Past(VecDeque<Shown>);

impl Past {
    pub(in crate::session) fn note(&mut self, frame: &Frame, jpeg: &Bytes) {
        self.0.push_back(Shown {
            captured_us: frame.captured_us,
            front: frame.frontmost.clone(),
            changed: frame.changed.clone(),
            jpeg: jpeg.clone(),
        });
        while self
            .0
            .front()
            .is_some_and(|first| first.captured_us + KEPT_US < frame.captured_us)
        {
            self.0.pop_front();
        }
    }

    /// The last frame captured by `at_us`.
    pub(in crate::session) fn before(&self, at_us: Micros) -> Option<&Shown> {
        self.0.iter().rev().find(|shown| shown.captured_us <= at_us)
    }

    /// Where the screen was changing by itself when an action began at `at_us`. `ours` is from
    /// when to when each other action of ours was changing the screen: what changed then may be
    /// its doing, so the second before the first of those that ran into this one is looked at.
    pub(in crate::session) fn by_itself(
        &self,
        at_us: Micros,
        ours: &[(Micros, Micros)],
    ) -> Vec<Rect> {
        let mut from_us = at_us;
        while let Some(start_us) = ours
            .iter()
            .filter(|(start_us, end_us)| {
                *start_us < from_us && from_us.saturating_sub(BY_ITSELF_US) <= *end_us
            })
            .map(|(start_us, _)| *start_us)
            .min()
        {
            from_us = start_us;
        }
        let changed = |shown: &'_ Shown| match &shown.changed {
            Changed::Rects { rects } => rects.clone(),
            _ => Vec::new(),
        };
        let mut all = Vec::new();
        for last in self.0.iter().filter(|shown| {
            shown.captured_us <= from_us && from_us <= shown.captured_us + BY_ITSELF_US
        }) {
            let earlier: Vec<Rect> = (self.0.iter())
                .filter(|shown| {
                    let apart = last.captured_us.checked_sub(shown.captured_us);
                    apart.is_some_and(|apart| AGAIN_US.contains(&apart))
                })
                .flat_map(changed)
                .collect();
            let again = |rect: &Rect| earlier.iter().any(|before| meet(before, rect));
            all.extend(changed(last).into_iter().filter(again));
        }
        all
    }

    /// Whether a frame captured after `from_us` changed the screen outside the places in `busy`,
    /// and at `place` when one is given.
    pub(in crate::session) fn changed(
        &self,
        from_us: Micros,
        busy: &[Rect],
        place: Option<Rect>,
    ) -> bool {
        self.0
            .iter()
            .filter(|shown| from_us < shown.captured_us)
            .any(|shown| match &shown.changed {
                Changed::Everything {} => true,
                Changed::Nothing {} => false,
                Changed::Rects { rects } => rects.iter().any(|rect| {
                    !busy.iter().any(|busy| within(rect, busy))
                        && place.is_none_or(|place| meet(rect, &place))
                }),
            })
    }
}

/// Whether the picture around `at` in `now` differs from the one in `before`, outside the places
/// in `busy`; `None` when it cannot be told: a picture does not decode, their sizes differ, or
/// most of what is around the point was changing by itself.
pub(in crate::session) fn differs(
    before: &Shown,
    now: &Bytes,
    at: Point,
    busy: &[Rect],
) -> Option<bool> {
    let (before, now) = (Picture::decode(&before.jpeg)?, Picture::decode(now)?);
    if (before.width, before.height) != (now.width, now.height) {
        return None;
    }
    let patch = patch([f64::from(now.width), f64::from(now.height)], at);
    let columns = patch.x as usize..(patch.x + patch.w) as usize;
    let rows = patch.y as usize..(patch.y + patch.h) as usize;
    let (mut compared, mut different) = (0u32, 0u32);
    for y in rows.clone() {
        for x in columns.clone() {
            let inside = |rect: &Rect| {
                let (x, y) = (x as f64, y as f64);
                x >= rect.x - SLACK
                    && y >= rect.y - SLACK
                    && x < rect.x + rect.w + SLACK
                    && y < rect.y + rect.h + SLACK
            };
            if busy.iter().any(inside) {
                continue;
            }
            compared += 1;
            let at = (y * now.width as usize + x) * 3;
            let apart: u32 = (at..at + 3)
                .map(|k| u32::from(before.rgb[k].abs_diff(now.rgb[k])))
                .sum();
            different += u32::from(apart > SAME_PIXEL);
        }
    }
    let whole = (rows.len() * columns.len()) as f64;
    (f64::from(compared) >= whole / 2.0)
        .then(|| f64::from(different) > (f64::from(compared) * MAY_DIFFER).ceil())
}

/// The patch compared around `at`, moved, not cut, to lie in an image of this size.
pub(in crate::session) fn patch([width, height]: [f64; 2], [x, y]: Point) -> Rect {
    let [w, h] = [PATCH[0].min(width), PATCH[1].min(height)];
    Rect {
        x: (x - w / 2.0).round().clamp(0.0, width - w),
        y: (y - h / 2.0).round().clamp(0.0, height - h),
        w,
        h,
    }
}

fn within(rect: &Rect, busy: &Rect) -> bool {
    rect.x >= busy.x - SLACK
        && rect.y >= busy.y - SLACK
        && rect.x + rect.w <= busy.x + busy.w + SLACK
        && rect.y + rect.h <= busy.y + busy.h + SLACK
}

fn meet(a: &Rect, b: &Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}
