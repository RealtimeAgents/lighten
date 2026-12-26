//! The controls of a window, for a frame or for a search.

use std::time::Instant;

use ra_protocol::{Element, Point, Rect};
use ra_shell::elements::{Node, Skip, Table, in_sight, tell_apart};
use ra_shell::place::shared;
use ra_shell::reading::{Read, Spot, WindowReader};
use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, TreeScope_Children, UIA_TextControlTypeId,
};
use windows::core::Result;

use super::{Access, Facts, each, role, roles, surface};
use crate::desktop::{self, Window};

pub struct Reader(Option<Access>);

impl Reader {
    /// Made on the thread that will use it.
    pub fn new() -> Self {
        Self(Access::new().ok())
    }

    /// Whether the system let it be made.
    pub fn is_there(&self) -> bool {
        self.0.is_some()
    }
}

impl Default for Reader {
    fn default() -> Self {
        Self::new()
    }
}

/// An object still to be looked at.
struct Next {
    one: IUIAutomationElement,
    /// What of the screen shows it.
    clip: Rect,
    /// The row without a name that it is in, which takes the first text inside it for one.
    row: Option<usize>,
    parent: Option<usize>,
    /// Its children came with it.
    has_family: bool,
}

impl Access {
    /// The objects in `one`. Every second level comes with the request for the one above it.
    fn inside(
        &self,
        one: &IUIAutomationElement,
        has_family: bool,
    ) -> Vec<(IUIAutomationElement, bool)> {
        // SAFETY: these give an array or an error. An object without children gives an error too.
        let found = unsafe {
            match has_family {
                true => one.GetCachedChildren(),
                false => one.FindAllBuildCache(TreeScope_Children, &self.controls, &self.family),
            }
        };
        let found = found.as_ref().ok().into_iter().flat_map(each);
        found.map(|one| (one, !has_family)).collect()
    }

    /// Reads a window as far as `what` and `goes_on` let it, with the live object of each control
    /// it lists.
    pub(super) fn walk(
        &self,
        what: &Read,
        goes_on: &dyn Fn() -> bool,
    ) -> Result<(Table, Vec<IUIAutomationElement>)> {
        let end = Instant::now() + what.time;
        let root = |window: u32| {
            let handle = Window(window).handle();
            // SAFETY: a window that is gone gives an error.
            unsafe {
                self.automation
                    .ElementFromHandleBuildCache(handle, &self.family)
            }
        };
        let mut secure = Vec::new();
        // What has the keyboard may be a password field that the walk does not reach in its time.
        if let Some((_, facts)) = self.focused()
            && facts.password
            && let Some(rect) = facts.rect
        {
            secure.push(rect);
        }
        let start = |one| Next {
            one,
            clip: what.visible,
            row: None,
            parent: None,
            has_family: true,
        };
        // The windows above come off the stack first: they are small, and this one may use up
        // the limits.
        let mut stack = vec![start(root(what.window)?)];
        stack.extend(
            what.above
                .iter()
                .filter_map(|window| root(*window).ok())
                .map(start),
        );
        let roots: Vec<u32> = std::iter::once(what.window)
            .chain(what.above.iter().copied())
            .collect();
        let (mut items, mut nodes, mut live) = (Vec::<Element>::new(), Vec::<Node>::new(), vec![]);
        let mut truncated = false;
        while let Some(next) = stack.pop() {
            if nodes.len() >= what.nodes || Instant::now() >= end || !goes_on() {
                truncated = true;
                break;
            }
            let facts = Facts::of(&next.one);
            // A menu or a dialog is a part of its window here too: each is read once.
            if next.parent.is_some() && facts.window != 0 && roots.contains(&facts.window) {
                continue;
            }
            let rect = facts.rect;
            // Out of sight, and so is everything in it.
            if !what.out_of_sight && rect.is_some_and(|rect| shared(&rect, &next.clip).is_none()) {
                continue;
            }
            let role = role(&facts);
            if facts.password
                && let Some(rect) = rect
                && !secure.contains(&rect)
            {
                secure.push(rect);
            }
            let place = nodes.len();
            let mut row = next.row;
            nodes.push(Node {
                parent: next.parent,
                role,
                kind: facts.telling(),
                name: facts.called(),
                control: None,
            });
            let seen = rect.is_some_and(|rect| in_sight(&rect, &[next.clip]));
            match (role, rect) {
                // One without a size is on the page for the page's own use: no scroll shows it.
                (Some(role), Some(rect)) if seen || what.out_of_sight => {
                    if items.len() < what.controls {
                        let name = facts.called();
                        nodes[place].control = Some(items.len());
                        if role == ra_protocol::ElementRole::Row && name.is_none() {
                            row = Some(items.len());
                        }
                        items.push(Element {
                            role,
                            name,
                            within: None,
                            value: facts.value(role),
                            enabled: facts.enabled,
                            rect,
                            out_of_sight: !seen,
                        });
                        live.push(next.one.clone());
                    } else {
                        // Password fields further on are still looked for, to be blacked out.
                        truncated = true;
                    }
                }
                _ if facts.kind == UIA_TextControlTypeId => {
                    if let Some(index) = row
                        && let Some(name) = facts.called()
                    {
                        items[index].name = Some(name);
                        row = None;
                    }
                }
                _ => {}
            }
            if facts.is_leaf(role) {
                continue;
            }
            let clip = match rect.filter(|_| facts.cuts()) {
                Some(rect) => shared(&rect, &next.clip).unwrap_or(Rect {
                    w: 0.0,
                    h: 0.0,
                    ..rect
                }),
                None => next.clip,
            };
            let inside = self.inside(&next.one, next.has_family);
            stack.extend(inside.into_iter().rev().map(|(one, has_family)| Next {
                one,
                clip,
                row,
                parent: Some(place),
                has_family,
            }));
        }
        tell_apart(&mut items, &nodes);
        let table = Table {
            pid: what.pid,
            window: what.window,
            items,
            secure,
            truncated,
        };
        Ok((table, live))
    }
}

impl WindowReader for Reader {
    fn read(&self, what: &Read, goes_on: &dyn Fn() -> bool) -> std::result::Result<Table, Skip> {
        let access = self.0.as_ref().ok_or(Skip::Unreadable)?;
        let read = access.walk(what, goes_on).map_err(|_| Skip::Unreadable)?;
        Ok(read.0)
    }

    fn at(&self, point: Point) -> std::result::Result<Spot, Skip> {
        let access = self.0.as_ref().ok_or(Skip::Unreadable)?;
        let window = Window::at(point).next().ok_or(Skip::NoWindow)?;
        let pid = window.pid();
        let mut spot = Spot {
            pid,
            app_id: desktop::app_id(pid),
            window: window.0,
            control: None,
            surface: None,
            beside: window.beside(),
        };
        // Another program's words are not asked for where this one's window or one that is left
        // out is: the caller looks at these first.
        if pid == desktop::own() {
            return Ok(spot);
        }
        let mut deepest = None;
        for (one, facts) in access.at(point) {
            if let (Some(role), Some(rect)) = (role(&facts), facts.rect) {
                spot.control = Some(Element {
                    role,
                    name: facts.called(),
                    within: None,
                    value: None,
                    enabled: facts.enabled,
                    rect,
                    out_of_sight: false,
                });
                return Ok(spot);
            }
            let is_window = facts.window == window.0;
            deepest.get_or_insert((one, facts));
            if is_window {
                break;
            }
        }
        spot.surface = deepest.and_then(|(one, facts)| {
            let inside = access.inside(&one, false);
            let bare = (inside.iter()).all(|(one, _)| roles::is_frame(&Facts::of(one)));
            surface(&facts, Some(&window.rect()), bare)
        });
        Ok(spot)
    }

    fn app_id(&self, pid: i64) -> Option<String> {
        desktop::app_id(pid)
    }
}
