//! Reading the objects of a window: each level of the tree is asked for at once, for every request
//! goes to the program and back.

use std::time::Instant;

use atspi::{CoordType, ObjectRefOwned, Role as Kind, State, StateSet};
use futures_util::future::{join_all, join3, join4};
use ra_protocol::{Point, Rect};
use ra_shell::place::shared;

use super::roles::{Facts, role};
use super::{ACCESSIBLE, Access, COMPONENT, Program, SELECTION, TEXT, VALUE};
use crate::x11::desktop::{self, Seen};

/// Of an object with more children than this the first ones are read: a table can have a million.
const CHILDREN: usize = 600;
/// So many objects are asked about at once: a program's queue of requests has an end.
const AT_ONCE: usize = 400;
/// Of a longer text the beginning is read: the model is told none that is longer.
const TEXT_READ: i32 = 200;

/// An object of a window.
#[derive(Debug, Clone)]
pub struct Found {
    pub one: ObjectRefOwned,
    pub facts: Facts,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    /// What of the screen shows it.
    pub clip: Rect,
}

/// From a program's own places to those of the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shift {
    pub by: [f64; 2],
    pub times: f64,
}

impl Shift {
    /// A place on the screen as its program counts it, for a question about a point.
    pub(super) fn back(&self, [x, y]: Point) -> (i32, i32, u32) {
        let back = |at: f64, by: f64| ((at - by) / self.times) as i32;
        (
            back(x, self.by[0]),
            back(y, self.by[1]),
            CoordType::Screen as u32,
        )
    }

    fn rect(&self, (x, y, w, h): (i32, i32, i32, i32)) -> Option<Rect> {
        // What has no place says so with the smallest number there is, or without a size.
        (w > 0 && h > 0 && x > i32::MIN && y > i32::MIN).then(|| Rect {
            x: f64::from(x) * self.times + self.by[0],
            y: f64::from(y) * self.times + self.by[1],
            w: f64::from(w) * self.times,
            h: f64::from(h) * self.times,
        })
    }
}

/// How far a walk goes.
pub struct Bounds<'a> {
    pub visible: Rect,
    /// What is out of sight is read too.
    pub out_of_sight: bool,
    pub nodes: usize,
    pub end: Instant,
    pub goes_on: &'a dyn Fn() -> bool,
}

#[derive(Default)]
pub struct Walked {
    /// Each after the one it is in, but not in the tree's order.
    pub all: Vec<Found>,
    pub roots: Vec<usize>,
    pub truncated: bool,
}

type Extents = (i32, i32, i32, i32);

impl Access {
    pub(super) async fn facts(&self, one: &ObjectRefOwned, shift: Shift) -> Facts {
        // Asked from the screen's corner; one that gives them from its window's does so anyway.
        let basic = join4(
            self.ask::<_, u32>(one, ACCESSIBLE, "GetRole", &()),
            self.ask::<_, StateSet>(one, ACCESSIBLE, "GetState", &()),
            self.text_of(one, ACCESSIBLE, "Name"),
            self.ask::<_, Extents>(one, COMPONENT, "GetExtents", &(CoordType::Screen as u32)),
        );
        let (kind, states, name, extents) = basic.await;
        let mut facts = Facts {
            kind: kind.and_then(|kind| Kind::try_from(kind).ok()),
            states: states.unwrap_or(StateSet::empty()),
            name,
            rect: extents.and_then(|extents| shift.rect(extents)),
            ..Facts::default()
        };
        self.more(one, &mut facts).await;
        facts
    }

    /// What only some controls have.
    async fn more(&self, one: &ObjectRefOwned, facts: &mut Facts) {
        use ra_protocol::ElementRole as R;
        let Some(role) = role(facts) else { return };
        if matches!(
            role,
            R::TextField | R::SearchField | R::TextArea | R::ComboBox | R::Stepper
        ) {
            let text = self.ask::<_, String>(one, TEXT, "GetText", &(0, TEXT_READ));
            facts.text = text.await.unwrap_or_default();
        }
        if role == R::PopUpButton {
            let item = self.ask::<_, ObjectRefOwned>(one, SELECTION, "GetSelectedChild", &0);
            if let Some(item) = item.await.filter(|item| !item.is_null()) {
                facts.text = self.text_of(&item, ACCESSIBLE, "Name").await;
            }
        }
        if role == R::Slider {
            let number = self.property(one, VALUE, "CurrentValue").await;
            facts.number = number.and_then(|number| f64::try_from(number).ok());
        }
        if facts.name.trim().is_empty() {
            let (help, said, beside) = join3(
                self.text_of(one, ACCESSIBLE, "Description"),
                self.ask::<_, std::collections::HashMap<String, String>>(
                    one,
                    ACCESSIBLE,
                    "GetAttributes",
                    &(),
                ),
                self.labelled(one),
            )
            .await;
            facts.help = help;
            let said = said.and_then(|mut said| said.remove("placeholder-text"));
            facts.hint = beside.or(said).unwrap_or_default();
        }
    }

    /// The words of the label that stands beside a control for it.
    async fn labelled(&self, one: &ObjectRefOwned) -> Option<String> {
        /// `ATSPI_RELATION_LABELLED_BY`.
        const LABELLED_BY: u32 = 2;
        let all: Vec<(u32, Vec<ObjectRefOwned>)> =
            self.ask(one, ACCESSIBLE, "GetRelationSet", &()).await?;
        let label = all.into_iter().find(|(kind, _)| *kind == LABELLED_BY)?;
        let label = label.1.into_iter().next()?;
        Some(self.text_of(&label, ACCESSIBLE, "Name").await).filter(|name| !name.trim().is_empty())
    }

    /// The object that a window of the server is, with how its places are read.
    pub(super) async fn window(&self, seen: &Seen) -> Option<(ObjectRefOwned, Shift)> {
        let Program { root, from_window } = self.program(seen.pid).await?;
        let mut tops = self.children(&root).await;
        if tops.is_empty() {
            // It is another program by now, or was started anew.
            self.programs.borrow_mut().remove(&seen.pid);
            let program = self.program(seen.pid).await?;
            tops = self.children(&program.root).await;
        }
        let title = seen.window.title().unwrap_or_default();
        let inner = desktop::inner(seen.window)?;
        let about = join_all(tops.into_iter().map(|top| async {
            let (name, extents, states) = join3(
                self.text_of(&top, ACCESSIBLE, "Name"),
                self.ask::<_, Extents>(&top, COMPONENT, "GetExtents", &(CoordType::Screen as u32)),
                self.ask::<_, StateSet>(&top, ACCESSIBLE, "GetState", &()),
            )
            .await;
            (top, name, extents, states)
        }));
        // By its title, else by its size and place, with some room for a frame.
        let apart = |(x, y, w, h): Extents| {
            let place = match from_window {
                true => 0.0,
                false => (f64::from(x) - inner.x).abs() + (f64::from(y) - inner.y).abs(),
            };
            place + (f64::from(w) - inner.w).abs() + (f64::from(h) - inner.h).abs()
        };
        let shown = about
            .await
            .into_iter()
            .filter_map(|(top, name, extents, states)| {
                let showing = states.is_some_and(|states| states.contains(State::Showing));
                let extents = extents.filter(|(_, _, w, h)| *w > 0 && *h > 0)?;
                showing.then_some((top, name, extents))
            });
        let best = shown.min_by(|a, b| {
            let rank = |one: &(ObjectRefOwned, String, Extents)| {
                (one.1 != title || title.is_empty(), apart(one.2))
            };
            let (a, b) = (rank(a), rank(b));
            a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
        })?;
        let (top, name, extents) = best;
        if name != title && apart(extents) > 200.0 {
            return None;
        }
        // On a display whose scale is larger, toolkits count in larger units.
        let times = (inner.w / f64::from(extents.2)).round().max(1.0);
        let by = match from_window {
            true => [inner.x, inner.y],
            false => [0.0; 2],
        };
        Some((top, Shift { by, times }))
    }

    /// The objects in `roots` as far as the bounds let them.
    pub(super) async fn walk(
        &self,
        roots: Vec<(ObjectRefOwned, Shift)>,
        bounds: &Bounds<'_>,
    ) -> Walked {
        let mut walked = Walked::default();
        let mut level: Vec<(ObjectRefOwned, Shift, Option<usize>, Rect)> = roots
            .into_iter()
            .map(|(one, shift)| (one, shift, None, bounds.visible))
            .collect();
        while !level.is_empty() {
            let rest = level.split_off(level.len().min(AT_ONCE));
            let left = bounds.end.saturating_duration_since(Instant::now());
            if walked.all.len() + level.len() > bounds.nodes || !(bounds.goes_on)() {
                walked.truncated = true;
                break;
            }
            let read = join_all(level.iter().map(|(one, shift, ..)| async move {
                let facts = self.facts(one, *shift);
                let (facts, children) = futures_util::future::join(facts, self.children(one)).await;
                (facts, children)
            }));
            let Ok(read) = tokio::time::timeout(left, read).await else {
                walked.truncated = true;
                break;
            };
            let mut next = Vec::new();
            for ((one, shift, parent, clip), (facts, mut children)) in level.into_iter().zip(read) {
                // A page of a set of tabs that is not the one shown, a menu that is closed.
                let hidden = !facts.has(State::Showing) || facts.has(State::Defunct);
                let outside = facts
                    .rect
                    .is_some_and(|rect| shared(&rect, &clip).is_none());
                if !bounds.out_of_sight && (hidden || outside) || facts.has(State::Defunct) {
                    continue;
                }
                let place = walked.all.len();
                match parent {
                    Some(parent) => walked.all[parent].children.push(place),
                    None => walked.roots.push(place),
                }
                let inside = match facts.rect.filter(|_| facts.cuts()) {
                    Some(rect) => shared(&rect, &clip).unwrap_or(Rect {
                        w: 0.0,
                        h: 0.0,
                        ..rect
                    }),
                    None => clip,
                };
                if !facts.is_leaf(role(&facts)) {
                    walked.truncated |= children.len() > CHILDREN;
                    children.truncate(CHILDREN);
                    let children = children.into_iter();
                    next.extend(children.map(|child| (child, shift, Some(place), inside)));
                }
                walked.all.push(Found {
                    one,
                    facts,
                    parent,
                    children: Vec::new(),
                    clip,
                });
            }
            level = rest;
            level.extend(next);
        }
        walked
    }

    pub(super) async fn states(&self, one: &ObjectRefOwned) -> StateSet {
        let states = self.ask::<_, StateSet>(one, ACCESSIBLE, "GetState", &());
        states.await.unwrap_or(StateSet::empty())
    }
}

impl Walked {
    /// Every object, each with those in it right after it.
    pub fn in_order(&self) -> Vec<usize> {
        let mut order = Vec::with_capacity(self.all.len());
        let mut stack: Vec<usize> = self.roots.iter().rev().copied().collect();
        while let Some(place) = stack.pop() {
            order.push(place);
            stack.extend(self.all[place].children.iter().rev());
        }
        order
    }

    /// From the deepest object that is read last outward: what lies at a point that the walk was for.
    pub fn outward(&self) -> impl Iterator<Item = &Found> {
        let mut deepest = None;
        let mut most = 0;
        for place in self.in_order() {
            let deep = std::iter::successors(Some(place), |at| self.all[*at].parent).count();
            // Of two that lie over each other the later one is drawn over the other.
            if self.all[place].facts.rect.is_some() && deep >= most {
                (deepest, most) = (Some(place), deep);
            }
        }
        std::iter::successors(deepest, |at| self.all[*at].parent).map(|at| &self.all[at])
    }
}
