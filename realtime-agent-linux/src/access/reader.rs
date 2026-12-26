//! The controls of a window, for a frame or for a search.

use std::time::{Duration, Instant};

use atspi::{ObjectRefOwned, State};
use ra_protocol::{Element, ElementRole, Point, Rect};
use ra_shell::elements::{Kind, Node, Skip, Table, in_sight, tell_apart};
use ra_shell::reading::{Read, Spot, WindowReader};

use super::walk::{Bounds, Walked};
use super::{Access, COMPONENT, role, surface};
use crate::x11::desktop::{self, Seen};

pub struct Reader(Option<Access>);

impl Reader {
    /// Made on the thread that will use it.
    pub fn new() -> Self {
        Self(Access::new())
    }

    /// Whether the desktop has the bus.
    pub fn is_there(&self) -> bool {
        self.0.is_some()
    }
}

impl Default for Reader {
    fn default() -> Self {
        Self::new()
    }
}

/// How much longer than its own time a read's one request may take.
const LAST: Duration = Duration::from_millis(250);

impl Access {
    /// Reads a window as far as `what` and `goes_on` let it, with the live object of each control
    /// it lists. None when its program tells nothing of it.
    pub(super) fn read(
        &self,
        what: &Read,
        goes_on: &dyn Fn() -> bool,
    ) -> Option<(Table, Vec<ObjectRefOwned>)> {
        let end = Instant::now() + what.time;
        let all = desktop::all();
        let of = |window: &u32| all.iter().find(|one| one.window.0 == *window);
        let front = of(&what.window)?;
        let above: Vec<&Seen> = what.above.iter().filter_map(of).collect();
        let bounds = Bounds {
            visible: what.visible,
            out_of_sight: what.out_of_sight,
            nodes: what.nodes,
            end,
            goes_on,
        };
        let walked = self.within(what.time + LAST, async {
            let mut roots = vec![self.window(front).await?];
            for one in above {
                roots.extend(self.window(one).await);
            }
            // A menu is a part of its window on this bus too: each is read once.
            let mut seen = Vec::new();
            roots.retain(|(one, _)| {
                !seen.contains(one) && {
                    seen.push(one.clone());
                    true
                }
            });
            Some(self.walk(roots, &bounds).await)
        });
        let walked = walked??;
        Some(listed(&walked, what))
    }

    /// The objects at a place of a window, the deepest first.
    pub(super) fn at(&self, window: &Seen, [x, y]: Point, wait: Duration) -> Walked {
        let spot = Rect {
            x: x.floor(),
            y: y.floor(),
            w: 1.0,
            h: 1.0,
        };
        let bounds = Bounds {
            visible: spot,
            out_of_sight: false,
            nodes: 4000,
            end: Instant::now() + wait,
            goes_on: &|| true,
        };
        let walked = self.within(wait + LAST, async {
            let root = self.window(window).await?;
            // Chromium says where things are as of the last question about a point. The answer to this
            // one may itself be from before: the walk says what is there.
            let at = root.1.back([x, y]);
            let _: Option<ObjectRefOwned> = self
                .ask(&root.0, COMPONENT, "GetAccessibleAtPoint", &at)
                .await;
            Some(self.walk(vec![root], &bounds).await)
        });
        walked.flatten().unwrap_or_default()
    }
}

/// The table of what a walk found, with the live object of each control.
fn listed(walked: &Walked, what: &Read) -> (Table, Vec<ObjectRefOwned>) {
    let (mut items, mut nodes, mut live) = (Vec::<Element>::new(), Vec::<Node>::new(), vec![]);
    let mut secure = Vec::new();
    let mut truncated = walked.truncated;
    // Where each object stands in the tree's order, and the row without a name that it is in, which
    // takes the first text inside it for one.
    let mut places = vec![0; walked.all.len()];
    let mut rows: Vec<Option<usize>> = vec![None; walked.all.len()];
    for at in walked.in_order() {
        let found = &walked.all[at];
        let facts = &found.facts;
        let role = role(facts);
        if role == Some(ElementRole::PasswordField)
            && let Some(rect) = facts.rect
        {
            secure.push(rect);
        }
        places[at] = nodes.len();
        let mut row = found.parent.and_then(|parent| rows[parent]);
        nodes.push(Node {
            parent: found.parent.map(|parent| places[parent]),
            role,
            kind: facts.telling(),
            name: facts.called(),
            control: None,
        });
        let shows = facts.has(State::Showing);
        let seen = shows
            && facts
                .rect
                .is_some_and(|rect| in_sight(&rect, &[found.clip]));
        match (role, facts.rect) {
            // One without a size is there for the page's own use: no scroll shows it.
            (Some(role), Some(rect)) if seen || what.out_of_sight => {
                if items.len() < what.controls {
                    let name = facts.called();
                    nodes[places[at]].control = Some(items.len());
                    if role == ElementRole::Row && name.is_none() {
                        row = Some(items.len());
                    }
                    items.push(Element {
                        role,
                        name,
                        within: None,
                        value: facts.value(role),
                        enabled: facts.has(State::Sensitive) || facts.has(State::Enabled),
                        rect,
                        out_of_sight: !seen,
                    });
                    live.push(found.one.clone());
                } else {
                    truncated = true;
                }
            }
            _ if facts.telling() == Kind::Text => {
                if let Some(index) = row
                    && let Some(name) = facts.called()
                    && items[index].name.is_none()
                {
                    items[index].name = Some(name);
                }
            }
            _ => {}
        }
        rows[at] = row;
    }
    tell_apart(&mut items, &nodes);
    let table = Table {
        pid: what.pid,
        window: what.window,
        items,
        secure,
        truncated,
    };
    (table, live)
}

impl WindowReader for Reader {
    fn read(&self, what: &Read, goes_on: &dyn Fn() -> bool) -> Result<Table, Skip> {
        let access = self.0.as_ref().ok_or(Skip::Unreadable)?;
        let read = access.read(what, goes_on).ok_or(Skip::Unreadable)?;
        Ok(read.0)
    }

    fn at(&self, point: Point) -> Result<Spot, Skip> {
        let access = self.0.as_ref().ok_or(Skip::Unreadable)?;
        let window = desktop::at(point).ok_or(Skip::NoWindow)?;
        let mut spot = Spot {
            pid: window.pid,
            app_id: window.app_id(),
            window: window.window.0,
            control: None,
            surface: None,
            beside: window.beside(),
        };
        // Another program's words are not asked for where this one's window or one that is left
        // out is: the caller looks at these first.
        if window.pid == desktop::own() {
            return Ok(spot);
        }
        let walked = access.at(&window, point, LAST);
        let mut deepest = None;
        for found in walked.outward() {
            if let (Some(role), Some(rect)) = (role(&found.facts), found.facts.rect) {
                spot.control = Some(Element {
                    role,
                    name: found.facts.called(),
                    within: None,
                    value: None,
                    enabled: found.facts.has(State::Sensitive),
                    rect,
                    out_of_sight: false,
                });
                return Ok(spot);
            }
            deepest.get_or_insert(found);
        }
        spot.surface = deepest.and_then(|found| {
            let bare = found.children.is_empty();
            surface(&found.facts, Some(&window.rect), bare)
        });
        Ok(spot)
    }

    fn app_id(&self, pid: i64) -> Option<String> {
        desktop::app_id(pid)
    }
}
