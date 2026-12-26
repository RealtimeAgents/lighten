//! The controls of the window in front beyond what a frame's own read reached. That read stops at
//! 0.1 s, so that no frame waits longer for it, and of a large page it finds the first part only.
//! The shell reads on beside the frames and sends the whole list (`ShellMessage::Elements`), up
//! to a second later. The frames' table is that list from then on, begun with what each frame's
//! own read finds, until one of them finds a control gone or moved.
//!
//! The part of the page a frame's read does not reach may still change without it: a page that
//! scrolls under a toolbar that stays. So a control there, and a name only that read found, counts
//! only while the picture has not changed where it is; the table says that there are more
//! (`truncated`) once a control is left out.

use std::collections::VecDeque;

use ra_protocol::{Element, Elements, Frame, FrameId, Geometry, Rect, WindowElements};
use tokio::time::Instant;

use super::changes::Changes;

/// As many frames as may come while the shell reads on: a second of them, at 60 a second.
const REMEMBERED: usize = 64;
/// A control this far from where it was, in image pixels, has not moved: a rectangle that is no
/// whole number of points comes out a little different from one read to the next.
const PLACE_PX: f64 = 1.0;

/// Which window a frame showed, and how.
struct Shown {
    id: FrameId,
    window: Option<(i64, u32)>,
    geometry: Geometry,
    received: Instant,
}

impl Shown {
    fn same_window(&self, other: &Shown) -> bool {
        self.window.is_some() && self.window == other.window && self.geometry == other.geometry
    }
}

#[derive(Default)]
pub(in crate::session) struct Whole {
    /// The last frames, oldest first: what the shell reads began at one of them.
    frames: VecDeque<Shown>,
    /// What the newest frame's own read found, when it was read on that frame's picture.
    own: Option<Elements>,
    /// The window's whole list, and when the frame came it was read from on.
    read: Option<(Elements, Instant)>,
}

impl Whole {
    /// A new frame: its table becomes the whole list, where that still holds. `changes` has
    /// noted the frame.
    pub(in crate::session) fn frame(
        &mut self,
        frame: &mut Frame,
        changes: &Changes,
        received: Instant,
    ) {
        let shown = Shown {
            id: frame.frame_id,
            window: frame
                .frontmost
                .as_ref()
                .and_then(|front| Some((front.pid, front.window.as_ref()?.id))),
            geometry: frame.geometry,
            received,
        };
        if self
            .frames
            .back()
            .is_some_and(|last| !last.same_window(&shown))
        {
            self.read = None;
        }
        self.frames.push_back(shown);
        if self.frames.len() > REMEMBERED {
            self.frames.pop_front();
        }
        self.own = frame.fresh_elements().cloned();
        self.complete(frame, changes);
    }

    /// The shell read the window of one of the last frames whole; `newest` is the newest frame.
    pub(in crate::session) fn read(
        &mut self,
        read: WindowElements,
        newest: &mut Frame,
        changes: &Changes,
    ) {
        let from = self.frames.iter().find(|shown| shown.id == read.frame_id);
        if let (Some(from), Some(last)) = (from, self.frames.back())
            && from.same_window(last)
        {
            self.read = Some((read.elements, from.received));
            self.complete(newest, changes);
        }
    }

    fn complete(&mut self, newest: &mut Frame, changes: &Changes) {
        let (Some(own), Some((whole, since))) = (&self.own, &self.read) else {
            return;
        };
        let there = own.truncated
            && own.items.len() <= whole.items.len()
            && own
                .items
                .iter()
                .zip(&whole.items)
                .all(|(a, b)| in_place(a, b));
        if !there {
            newest.elements = Some(own.clone());
            self.read = None;
            return;
        }
        let rest = &whole.items[own.items.len()..];
        let mut items = own.items.clone();
        // A row's name is the first text in it, which the frame's read may have stopped short of,
        // as of the others of a control's name.
        for (item, read) in items.iter_mut().zip(&whole.items) {
            let name = item.name.is_none() && read.name.is_some();
            let within = item.within.is_none() && read.within.is_some();
            if !(name || within) || changes.changed_after(item.rect, *since) {
                continue;
            }
            if name {
                item.name.clone_from(&read.name);
            }
            if within && item.name == read.name {
                item.within.clone_from(&read.within);
            }
        }
        items.extend(
            rest.iter()
                .filter(|element| !changes.changed_after(element.rect, *since))
                .cloned(),
        );
        newest.elements = Some(Elements {
            truncated: whole.truncated || items.len() < whole.items.len(),
            items,
        });
    }
}

/// Whether `a` and `b` are one control at two times, where it was: its name may be another
/// (Pause that became Play).
fn in_place(a: &Element, b: &Element) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() <= PLACE_PX;
    let same =
        |a: &Rect, b: &Rect| near(a.x, b.x) && near(a.y, b.y) && near(a.w, b.w) && near(a.h, b.h);
    a.role == b.role && same(&a.rect, &b.rect)
}

/// Whether `now` lists the controls `then` did, each just as it was, and at most goes on where
/// `then` was cut short.
pub(in crate::session) fn goes_on(then: Option<&Elements>, now: Option<&Elements>) -> bool {
    match (then, now) {
        (Some(then), Some(now)) if then.truncated => {
            let same = then
                .items
                .iter()
                .zip(&now.items)
                .all(|(a, b)| a.reads_as(b));
            then.items.len() <= now.items.len() && same
        }
        (Some(then), Some(now)) => then.read_as(now),
        _ => then == now,
    }
}
