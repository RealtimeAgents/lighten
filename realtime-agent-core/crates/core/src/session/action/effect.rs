//! What is different on the screen since an action. Whether that is what the action was for only
//! whoever asked for it can say, so nothing here says that it worked or did not: the control it
//! was on, the window in front and the other controls are looked up in the frame the action was
//! decided on and in the newest one, and where no control is known, in a game or on a canvas, the
//! picture around the point is compared. A place that was changing before the action is no news.

use bytes::Bytes;
use ra_protocol::{
    Action, Element, ElementRole, Elements, Frame, FrameId, Frontmost, HasKeyboard, Micros, Point,
    Rect,
};
use serde::Serialize;

use crate::locate::{self, centre, takes_text};
use crate::session::screen::past::{self, Past};
use crate::{numbers, prompt};

/// What a frame showed of the front window.
#[derive(Clone, Default)]
pub(in crate::session) struct Screen {
    /// The app's process and the window's number.
    pub(in crate::session) window: Option<(i64, u32)>,
    /// Its controls, when they were read on this frame's picture.
    pub(in crate::session) elements: Option<Elements>,
}

impl Screen {
    pub(in crate::session) fn of(frame: &Frame) -> Self {
        Self {
            window: frame
                .frontmost
                .as_ref()
                .and_then(|front| Some((front.pid, front.window.as_ref()?.id))),
            elements: frame.fresh_elements().cloned(),
        }
    }
}

/// What is different on the screen since an action that ran.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Effect {
    /// Whether anything is, but for what was changing before the action.
    pub changed: bool,
    /// What, in words for a model: the nearest to the action first, and little of it.
    pub text: String,
}

/// What an action was on.
pub(in crate::session) struct Look {
    /// The front window as the frame the action was decided on showed it.
    pub(in crate::session) basis: Screen,
    /// The action's own point, else that of the last one in this window.
    pub(in crate::session) near: Option<Point>,
    /// What was different near it before the screen came to rest, for who waits for that alone.
    pub(in crate::session) soon: Option<Effect>,
    /// The frame that was last looked at for that, and the time of its table: more of its controls
    /// may be read later.
    pub(in crate::session) seen: Option<(FrameId, u64)>,
}

/// What there is to compare once the screen is at rest after an action.
pub(in crate::session) struct Since<'a> {
    pub(in crate::session) action: &'a Action,
    pub(in crate::session) look: &'a Look,
    pub(in crate::session) past: &'a Past,
    /// The newest frame, and its picture.
    pub(in crate::session) frame: &'a Frame,
    pub(in crate::session) jpeg: &'a Bytes,
    /// When the action's first and last events were posted.
    pub(in crate::session) posted_us: (Micros, Micros),
    /// From when to when each other action of ours was changing the screen.
    pub(in crate::session) ours: Vec<(Micros, Micros)>,
    /// The gate saw the screen change after it, beyond where it was changing by itself.
    pub(in crate::session) changed: bool,
    /// What had the keyboard as its text went out, when the shell says.
    pub(in crate::session) into: Option<&'a HasKeyboard>,
}

/// Whether what a model sends as this action shows on the screen by itself: not a wait, a move, a
/// key or a button that goes down, nor a key of the computer's own.
pub(in crate::session) fn shows(action: &Action) -> bool {
    !ra_protocol::keys::to_computer(action)
        && !matches!(
            action,
            Action::MouseDown { .. }
                | Action::Move { .. }
                | Action::KeyDown { .. }
                | Action::KeyUp { .. }
                // The control it brings into view is looked for afterwards (`reveal.rs`).
                | Action::Reveal { .. }
                | Action::Wait { .. }
                | Action::ReleaseAll {}
        )
}

/// All that is known of an action after which the next one came at once.
pub(in crate::session) const RAN_ON: &str = "the next command ran right after it";

/// Where an action shows: a drag, where it ended.
pub(in crate::session) fn place(action: &Action) -> Option<Point> {
    match action {
        Action::Drag { to, .. } => Some(*to),
        _ => locate::point(action),
    }
}

impl Since<'_> {
    /// What is different, and whether what is nearest to the action is: who waits for that alone
    /// is told at once, and not when the whole screen has come to rest.
    pub(in crate::session) fn effect(&self) -> (Effect, bool) {
        let (start_us, end_us) = self.posted_us;
        let newest_us = self.frame.captured_us;
        // What shows after the next action began may be the next one's: that one tells it.
        let followed = (self.ours.iter()).any(|(at, _)| (start_us + 1..=newest_us).contains(at));
        let before = self.past.before(start_us);
        let front = (before.and_then(|was| was.front.as_ref()))
            .zip(self.frame.frontmost.as_ref())
            .and_then(|(was, is)| in_front(was, is))
            .filter(|_| !followed);
        if let Some((true, fact)) = front {
            return (told(true, vec![fact]), true);
        }

        // The controls of the same window, once they were read after the action.
        let screen = Screen::of(self.frame);
        let basis = &self.look.basis;
        let tables = (basis.elements.as_ref().zip(screen.elements.as_ref()))
            .filter(|_| newest_us > end_us && screen.window == basis.window);
        let same = tables.map_or(Vec::new(), |(was, now)| numbers::same(was, now));
        let own = tables.and_then(|(was, _)| self.on(was));
        let on = tables.zip(own).map(|((was, now), own)| {
            let stayed = same.iter().find(|(o, _)| *o == own);
            (&was.items[own], stayed.map(|(_, n)| &now.items[*n]))
        });
        let busy = self.past.by_itself(start_us, &self.ours);
        let (mut news, mut soon, fact) = self.nearest(on, &busy);
        let mut facts = Vec::from_iter(self.typed_into(on.map(|(was, _)| was)));
        facts.extend(fact);
        if followed && (news || self.changed) {
            facts.push(RAN_ON.into());
            return (told(true, facts), soon);
        }
        if let Some((_, title)) = front {
            (news, soon) = (true, true);
            facts.push(title);
        }
        if let Some((was, now)) = tables {
            let (others, menu) = self.others(was, now, &same, own);
            news |= !others.is_empty();
            // Without a control or a point of its own, what it changed is all there is of it.
            let nowhere = on.is_none() && place(self.action).is_none();
            soon |= menu || nowhere && !others.is_empty();
            facts.extend(others);
        }

        let other = |what: &str| match facts.is_empty() {
            true => what.to_string(),
            false => format!("{what} else"),
        };
        // The gate takes what changed once shortly before for what changes by itself.
        let changed = self.changed || self.past.changed(end_us, &busy, None);
        if !news && changed {
            facts.push(other("something") + " on the screen changed");
        } else if !news && self.past.changed(end_us, &[], None) {
            facts.push(other("nothing") + " changed but what was changing before it");
        } else if !news {
            facts = vec!["nothing on the screen changed".into()];
        }
        (told(news || changed, facts), soon)
    }

    /// Where the text went, when that is not the box it was meant for (`on`), or no box is known: a
    /// title that was not open for writing leaves the keyboard with the sheet behind it.
    fn typed_into(&self, on: Option<&Element>) -> Option<String> {
        let HasKeyboard { role, name } = self.into?;
        if on.is_some_and(|on| on.name.as_deref() == Some(name)) {
            return None;
        }
        let role = role.map_or("what is called", prompt::role_words);
        Some(format!(
            "it was typed into {role} `{}`",
            prompt::quoted(name)
        ))
    }

    /// The control among `was` that the action was on: the one at its point, and for text the box
    /// that was clicked before it.
    fn on(&self, was: &Elements) -> Option<usize> {
        match self.action {
            Action::Type { .. } => {
                (was.index_at(self.look.near?)).filter(|on| takes_text(&was.items[*on]))
            }
            action => was.index_at(place(action)?),
        }
    }

    /// What is told of the control the action was `on`, as it was and as it is, or else of the
    /// picture around its point; whether that is different, and whether it is told at once.
    fn nearest(
        &self,
        on: Option<(&Element, Option<&Element>)>,
        busy: &[Rect],
    ) -> (bool, bool, Option<String>) {
        let at = place(self.action);
        let picture = || at.and_then(|at| self.picture_changed(at, busy));
        let cut = matches!(&self.frame.elements, Some(now) if now.truncated);
        let (news, soon, fact) = match on {
            Some((was, Some(now))) => {
                let mut what = changes(was, now, true);
                what.extend(moved(was, now));
                // A click shows on a box or a row in the picture only. A button lights up under
                // the pointer whether or not anything comes of the click.
                let by_its_look = takes_text(was) || was.role == ElementRole::Row;
                if !what.is_empty() {
                    (true, true, format!("{} {}", named(was), what.join(", ")))
                } else if at.is_none() && now.value.is_none() {
                    // Text went into it that the shell does not give: a long one, or a password.
                    return (false, false, None);
                } else if by_its_look && picture() == Some(true) {
                    let what = "reads as before, the picture there changed";
                    (true, true, format!("{} {what}", named(was)))
                } else if self.past.changed(self.posted_us.1, busy, Some(was.rect)) {
                    (false, false, format!("{} reads as before", named(was)))
                } else {
                    (false, false, format!("{} is as it was", named(was)))
                }
            }
            // Not at once: a window that is drawn again lists less for a moment. And a table cut
            // short may leave it out.
            Some((was, None)) if !cut => {
                (true, false, format!("{} is no longer there", named(was)))
            }
            _ => match picture() {
                Some(true) => (true, true, "the picture around its point changed".into()),
                Some(false) => (
                    false,
                    false,
                    "the picture around its point is as it was".into(),
                ),
                None if at.is_some_and(|at| busy.iter().any(|busy| busy.holds(at))) => {
                    let what = "the picture around its point was changing before it";
                    (false, false, what.into())
                }
                None => return (false, false, None),
            },
        };
        (news, soon, Some(fact))
    }

    /// Whether the picture around `at` changed; `None` when that cannot be told, as where a video
    /// plays.
    fn picture_changed(&self, at: Point, busy: &[Rect]) -> Option<bool> {
        if busy.iter().any(|busy| busy.holds(at)) {
            return None;
        }
        let (start_us, end_us) = self.posted_us;
        let there = past::patch(self.frame.geometry.image.map(f64::from), at);
        // Most frames need no decoding: nothing changed there.
        match self.past.changed(end_us, busy, Some(there)) {
            true => past::differs(self.past.before(start_us)?, self.jpeg, at, busy),
            false => Some(false),
        }
    }

    /// What is told of the controls beside `own`, of which `same` are in both tables: the nearest
    /// that changed by its name, and how many more did, came and went; and whether a menu opened.
    fn others(
        &self,
        was: &Elements,
        now: &Elements,
        same: &[(usize, usize)],
        own: Option<usize>,
    ) -> (Vec<String>, bool) {
        let differ = |&(o, n): &(usize, usize)| {
            let what = changes(&was.items[o], &now.items[n], false);
            (Some(o) != own && !what.is_empty()).then(|| (&was.items[o], what.join(", ")))
        };
        let changed: Vec<(&Element, String)> = same.iter().filter_map(differ).collect();
        let far = |(element, _): &&(&Element, String)| {
            let ([ex, ey], [x, y]) = (centre(&element.rect), self.look.near.unwrap_or_default());
            (ex - x).hypot(ey - y)
        };
        let nearest = (changed.iter()).min_by(|a, b| far(a).total_cmp(&far(b)));

        let mut stayed = [vec![false; was.items.len()], vec![false; now.items.len()]];
        for &(o, n) in same {
            (stayed[0][o], stayed[1][n]) = (true, true);
        }
        // Of its own it is told already, and what a table cut short leaves out is not known.
        let gone = |(o, stayed): &(usize, &bool)| !**stayed && !now.truncated && Some(*o) != own;
        let went = stayed[0].iter().enumerate().filter(gone).count();
        let came =
            (now.items.iter().zip(&stayed[1])).filter(|(_, stayed)| !**stayed && !was.truncated);
        let came: Vec<ElementRole> = came.map(|(element, _)| element.role).collect();

        let more = changed.len().saturating_sub(1);
        let counts = [(more, "more changed"), (came.len(), "came"), (went, "went")];
        let counts = counts.iter().filter(|(n, _)| *n > 0);
        let counts: Vec<String> = counts.map(|(n, did)| format!("{n} {did}")).collect();
        let counts = (!counts.is_empty()).then(|| format!("controls: {}", counts.join(", ")));
        let nearest = nearest.map(|(was, what)| format!("{} {what}", named(was)));
        let facts = nearest.into_iter().chain(counts).collect();
        (facts, came.contains(&ElementRole::MenuItem))
    }
}

fn told(changed: bool, facts: Vec<String>) -> Effect {
    Effect {
        changed,
        text: facts.join("; "),
    }
}

/// The window that came to the front, by its title, or the new title of the one that stayed, and
/// which of the two it is.
fn in_front(was: &Frontmost, is: &Frontmost) -> Option<(bool, String)> {
    let of = |front: &Frontmost| (front.pid, front.window.as_ref().map(|window| window.id));
    let title = |front: &Frontmost| front.window.as_ref()?.title.clone();
    let (another, now) = (of(was) != of(is), title(is));
    let fact = match now.as_deref().map(prompt::quoted) {
        Some(now) if another => format!("the window in front is now `{now}` of {}", is.app),
        None if another => format!("{} is in front now", is.app),
        Some(title_now) if title(was) != now => format!("the window's title is now `{title_now}`"),
        _ => return None,
    };
    Some((another, fact))
}

/// What differs in `now` from `was`. `own`: the action was on it; the value of another slider, a
/// video's seek bar or a meter, moves by itself.
fn changes(was: &Element, now: &Element, own: bool) -> Vec<String> {
    let mut changes = Vec::new();
    // A read that ran out of time leaves a name out.
    if let (Some(was), Some(now)) = (&was.name, &now.name)
        && was != now
    {
        changes.push(format!("is now `{}`", prompt::quoted(now)));
    }
    if was.value != now.value && (own || was.role != ElementRole::Slider) {
        changes.push(match (&was.value, &now.value) {
            (_, Some(value)) => format!("now reads `{}`", prompt::quoted(value)),
            // The shell gives no value for an empty box, nor for a long text.
            (was, None) => {
                let was = was.as_deref().unwrap_or_default();
                format!("no longer reads `{}`", prompt::quoted(was))
            }
        });
    }
    if was.enabled != now.enabled {
        changes.push(
            if now.enabled {
                "is enabled now"
            } else {
                "is disabled now"
            }
            .into(),
        );
    }
    changes
}

/// Less than this many pixels is no move.
const MOVED_PX: f64 = 4.0;

fn moved(was: &Element, now: &Element) -> Option<String> {
    let ([x0, y0], [x1, y1]) = (centre(&was.rect), centre(&now.rect));
    let (dx, dy) = (x1 - x0, y1 - y0);
    let way = match (dy.abs() >= dx.abs(), dy > 0.0, dx > 0.0) {
        (true, true, _) => "down",
        (true, false, _) => "up",
        (false, _, true) => "right",
        (false, _, false) => "left",
    };
    (dx.abs().max(dy.abs()) >= MOVED_PX).then(|| format!("moved {way}"))
}

/// "button `Pause (k)`".
fn named(element: &Element) -> String {
    let role = prompt::role_words(element.role);
    match &element.name {
        Some(name) => format!("{role} `{}`", prompt::quoted(name)),
        None => format!("the {role} without a name"),
    }
}
