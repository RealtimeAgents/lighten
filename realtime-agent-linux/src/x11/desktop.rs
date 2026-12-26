//! The windows on the screen, front to back, and the programs they belong to: the server's own
//! order and places, with what the window manager says of them (EWMH). A program's id is the class
//! of its window (`WM_CLASS`) in small letters: it is what a file in the menu names it by, and what
//! every list of apps can be written with.

use std::collections::HashMap;
use std::time::Duration;

use ra_protocol::{Display, Frontmost, Point, Rect, Window as FrontWindow};
use ra_shell::frames::{Desk, Front};
use ra_shell::landing::WindowAt;
use ra_shell::place::{shared, uncovered};
use ra_shell::privacy::PasswordManagers;
use x11rb::protocol::res::{ClientIdMask, ClientIdSpec, ConnectionExt as _};
use x11rb::protocol::shape::{ConnectionExt as _, SK};
use x11rb::protocol::xproto::{
    AtomEnum, ButtonMask, ClientMessageEvent, ConnectionExt as _, EventMask, GetPropertyReply,
    KeyButMask, MapState, QueryPointerReply, Window as Id, WindowClass,
};
use x11rb::rust_connection::RustConnection;

use super::capture::is_composited;
use super::{displays, server};
use crate::open::menu_name;

/// A window that programs know by this number: the one the program made, not the frame that the
/// window manager put around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Window(pub u32);

/// What kind of thing a window is on the desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// An app's window, as a taskbar lists them.
    Ordinary,
    /// An app's too, but a dialog, a palette or a splash of another one.
    Aside,
    /// It belongs to no window manager: a menu, a tip, a list that dropped down.
    Menu,
    /// A panel along an edge.
    Panel,
    /// The desktop itself, with its icons.
    Desktop,
}

/// A window as it was at one look.
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    pub window: Window,
    /// Itself, or its frame: a child of the root.
    pub outer: Id,
    /// Where it is seen, with its title bar and without its shadow.
    pub rect: Rect,
    pub pid: i64,
    /// The class of its program, as the program wrote it; empty when it did not.
    pub class: String,
    pub kind: Kind,
}

fn property(x: &RustConnection, window: Id, name: u32) -> Option<GetPropertyReply> {
    let asked = x.get_property(false, window, name, AtomEnum::ANY, 0, 4096);
    asked.ok()?.reply().ok().filter(|got| got.value_len > 0)
}

/// Asks the same of each, all at once, and then takes the answers: one wait in place of many.
fn each<T: Copy, C, A>(
    all: impl IntoIterator<Item = T>,
    ask: impl Fn(T) -> Option<C>,
    answer: impl Fn(C) -> Option<A>,
) -> Vec<(T, Option<A>)> {
    let asked: Vec<_> = all.into_iter().map(|one| (one, ask(one))).collect();
    let answered = asked.into_iter();
    answered
        .map(|(one, asked)| (one, asked.and_then(&answer)))
        .collect()
}

/// The windows the window manager keeps, by their frames. Their order is the server's to say: not every
/// manager has a list in that order.
fn framed() -> HashMap<Id, Window> {
    let x = server();
    let list = property(&x.connection, x.root, x.atoms._NET_CLIENT_LIST);
    let list: Vec<Id> = list
        .and_then(|list| list.value32().map(Iterator::collect))
        .unwrap_or_default();
    let mut climbs: Vec<(Id, Id)> = list.into_iter().map(|window| (window, window)).collect();
    let mut framed = HashMap::new();
    while !climbs.is_empty() {
        let up = each(
            climbs,
            |(_, at)| x.connection.query_tree(at).ok(),
            |asked| asked.reply().ok(),
        );
        climbs = Vec::new();
        for ((window, at), tree) in up {
            match tree {
                Some(tree) if tree.parent == x.root => {
                    framed.insert(at, Window(window));
                }
                Some(tree) if tree.parent != x11rb::NONE => climbs.push((window, tree.parent)),
                // It is gone.
                _ => {}
            }
        }
    }
    framed
}

/// The four sides of a property such as `_NET_FRAME_EXTENTS`: left, right, top, bottom.
fn sides(got: Option<GetPropertyReply>) -> [f64; 4] {
    let mut sides = [0.0; 4];
    let read = got.as_ref().and_then(GetPropertyReply::value32);
    for (side, value) in sides.iter_mut().zip(read.into_iter().flatten()) {
        *side = value.into();
    }
    sides
}

/// The second of the two words in `WM_CLASS`.
pub fn class_of(value: &[u8]) -> String {
    let mut words = value.split(|byte| *byte == 0);
    let class = words.nth(1).unwrap_or_default();
    String::from_utf8_lossy(class).into_owned()
}

/// Whose window it is, as the server knows it: for a program that does not say.
fn client_pid(x: &RustConnection, window: Id) -> Option<i64> {
    let asked = [ClientIdSpec {
        client: window,
        mask: ClientIdMask::LOCAL_CLIENT_PID,
    }];
    let known = x.res_query_client_ids(&asked).ok()?.reply().ok()?;
    let id = known.ids.first()?.value.first()?;
    Some(i64::from(*id))
}

/// Every window that can be seen, the topmost first.
pub fn all() -> Vec<Seen> {
    let x = server();
    let (c, atoms) = (&x.connection, &x.atoms);
    let tree = c
        .query_tree(x.root)
        .ok()
        .and_then(|asked| asked.reply().ok());
    let mut tops = tree.map(|tree| tree.children).unwrap_or_default();
    tops.reverse();
    let framed = framed();
    let about = each(
        tops,
        |top| c.get_window_attributes(top).ok(),
        |asked| asked.reply().ok(),
    );
    let shown: Vec<(Id, Window, bool)> = about
        .into_iter()
        .filter_map(|(top, about)| {
            let about = about?;
            let seen =
                about.map_state == MapState::VIEWABLE && about.class == WindowClass::INPUT_OUTPUT;
            let window = framed.get(&top).copied();
            // What is no window of the manager's and is none that goes past it is the manager's own.
            let window = window.or(about.override_redirect.then_some(Window(top)));
            window
                .filter(|_| seen)
                .map(|window| (top, window, framed.contains_key(&top)))
        })
        .collect();
    let current = property(c, x.root, atoms._NET_CURRENT_DESKTOP);
    let current = current.and_then(|got| got.value32()?.next());
    let desktop = c
        .intern_atom(false, b"_NET_WM_DESKTOP")
        .ok()
        .and_then(|asked| asked.reply().ok())
        .map_or(0, |reply| reply.atom);
    let asked: Vec<_> = shown
        .into_iter()
        .map(|(top, window, managed)| {
            let id = window.0;
            let get = |name: u32| c.get_property(false, id, name, AtomEnum::ANY, 0, 1024).ok();
            (
                (top, window, managed),
                c.get_geometry(id).ok(),
                c.translate_coordinates(id, x.root, 0, 0).ok(),
                [
                    get(atoms._NET_FRAME_EXTENTS),
                    get(atoms._GTK_FRAME_EXTENTS),
                    get(atoms._NET_WM_PID),
                    get(AtomEnum::WM_CLASS.into()),
                    get(atoms._NET_WM_WINDOW_TYPE),
                    get(atoms._NET_WM_STATE),
                    get(AtomEnum::WM_TRANSIENT_FOR.into()),
                    get(desktop),
                ],
            )
        })
        .collect();
    let mut all = Vec::new();
    for ((outer, window, managed), size, at, properties) in asked {
        let size = size.and_then(|asked| asked.reply().ok());
        let at = at.and_then(|asked| asked.reply().ok());
        let [frame, shadow, pid, class, kinds, states, owner, on] = properties.map(|asked| {
            let got = asked?.reply().ok()?;
            (got.value_len > 0).then_some(got)
        });
        let (Some(size), Some(at)) = (size, at) else {
            continue;
        };
        let atoms_in = |got: &Option<GetPropertyReply>| -> Vec<u32> {
            let read = got.as_ref().and_then(GetPropertyReply::value32);
            read.into_iter().flatten().collect()
        };
        // On another desktop of the user's; all ones for one that is on every desktop.
        let on = atoms_in(&on).first().copied();
        if managed && on.is_some_and(|on| on != u32::MAX && Some(on) != current) {
            continue;
        }
        let (kinds, states) = (atoms_in(&kinds), atoms_in(&states));
        let [left, right, top, bottom] = sides(frame);
        let [no_left, no_right, no_top, no_bottom] = sides(shadow);
        let rect = Rect {
            x: f64::from(at.dst_x) - left + no_left,
            y: f64::from(at.dst_y) - top + no_top,
            w: f64::from(size.width) + left + right - no_left - no_right,
            h: f64::from(size.height) + top + bottom - no_top - no_bottom,
        };
        // One without a size to be seen is a program's own means to an end.
        if rect.w < 2.0 || rect.h < 2.0 {
            continue;
        }
        let kind = match () {
            () if !managed => Kind::Menu,
            () if kinds.contains(&atoms._NET_WM_WINDOW_TYPE_DESKTOP) => Kind::Desktop,
            () if kinds.contains(&atoms._NET_WM_WINDOW_TYPE_DOCK) => Kind::Panel,
            () if owner.is_some()
                || states.contains(&atoms._NET_WM_STATE_SKIP_TASKBAR)
                || !(kinds.is_empty() || kinds.contains(&atoms._NET_WM_WINDOW_TYPE_NORMAL)) =>
            {
                Kind::Aside
            }
            () => Kind::Ordinary,
        };
        let pid = pid.and_then(|got| got.value32()?.next()).map(i64::from);
        all.push(Seen {
            window,
            outer,
            rect,
            pid: pid.or_else(|| client_pid(c, window.0)).unwrap_or(0),
            class: class.map(|got| class_of(&got.value)).unwrap_or_default(),
            kind,
        });
    }
    all
}

impl Seen {
    pub fn app_id(&self) -> Option<String> {
        match self.class.is_empty() {
            true => program(self.pid),
            false => Some(self.class.to_lowercase()),
        }
    }

    /// What the menu calls its program, else its own word for itself.
    pub fn app_name(&self) -> Option<String> {
        let id = self.app_id()?;
        Some(menu_name(&id).unwrap_or(match self.class.is_empty() {
            true => id,
            false => self.class.clone(),
        }))
    }

    pub fn is_system(&self) -> bool {
        matches!(self.kind, Kind::Menu | Kind::Panel | Kind::Desktop)
    }

    fn named(&self) -> Frontmost {
        Frontmost {
            app: self.app_name().unwrap_or_default(),
            bundle_id: self.app_id(),
            pid: self.pid,
            window: Some(FrontWindow {
                id: self.window.0,
                title: self.window.title(),
            }),
        }
    }

    /// Its app and itself, when it is an ordinary window beside the one in front: it comes to the
    /// front when it is opened. What lies under a dialog of its own app does not.
    pub fn beside(&self) -> Option<Frontmost> {
        let front = front()?;
        let apart = *self != front
            && self.pid != own()
            && (self.pid != front.pid || front.kind == Kind::Ordinary);
        (apart && self.kind == Kind::Ordinary).then(|| self.named())
    }

    /// Whether a place is where the button is that closes it. Where a window manager puts it is no
    /// program's to ask, but it is the outermost one: in the right corner, or the left one of a
    /// frame that the manager drew.
    pub fn closes(&self, [x, y]: Point) -> bool {
        let inner = inner(self.window).unwrap_or(self.rect);
        let (bar, framed) = match inner.y - self.rect.y {
            // The program draws its title bar itself, as tall as the desktops' own style has it.
            none if none < 1.0 => (46.0, false),
            bar => (bar, true),
        };
        let (right, left) = (self.rect.x + self.rect.w - x, x - self.rect.x);
        let in_corner = (0.0..bar * 1.2).contains(&right) || framed && (0.0..bar).contains(&left);
        self.rect.holds([x, y]) && y - self.rect.y < bar && in_corner && self.kind != Kind::Menu
    }
}

/// Where the part of a window is that its program draws.
pub fn inner(window: Window) -> Option<Rect> {
    let x = server();
    let size = x.connection.get_geometry(window.0).ok()?;
    let at = x
        .connection
        .translate_coordinates(window.0, x.root, 0, 0)
        .ok()?;
    let (size, at) = (size.reply().ok()?, at.reply().ok()?);
    Some(Rect {
        x: at.dst_x.into(),
        y: at.dst_y.into(),
        w: size.width.into(),
        h: size.height.into(),
    })
}

impl Window {
    /// The one that a click at a place goes to.
    pub fn under(point: Point) -> Self {
        Self(at(point).map_or(x11rb::NONE, |one| one.window.0))
    }

    /// The program whose window it is; 0 for one that is gone.
    pub fn pid(self) -> i64 {
        let all = all();
        all.iter()
            .find(|one| one.window == self)
            .map_or(0, |one| one.pid)
    }

    /// The one with the keyboard, as the window manager says.
    pub fn front() -> Option<Self> {
        let x = server();
        let got = property(&x.connection, x.root, x.atoms._NET_ACTIVE_WINDOW)?;
        let front = got.value32()?.next()?;
        (front != x11rb::NONE).then_some(Self(front))
    }

    pub fn title(self) -> Option<String> {
        let x = server();
        let get = |name| property(&x.connection, self.0, name);
        let title = get(x.atoms._NET_WM_NAME).or_else(|| get(AtomEnum::WM_NAME.into()))?;
        Some(String::from_utf8_lossy(&title.value).into_owned())
    }

    /// Asks the window manager to bring it to the front, in the user's name.
    pub fn activate(self) {
        let x = server();
        // 2: a taskbar asks, not the program itself, whom a manager may refuse.
        let event =
            ClientMessageEvent::new(32, self.0, x.atoms._NET_ACTIVE_WINDOW, [2, 0, 0, 0, 0]);
        let to = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        let _ = x.connection.send_event(false, x.root, to, event);
        let _ = x11rb::connection::Connection::flush(&x.connection);
    }
}

/// The window in front, as it is now.
pub fn front() -> Option<Seen> {
    let front = Window::front()?;
    all().into_iter().find(|one| one.window == front)
}

/// The one that a click at a place goes to: the server says it, with every window's own say on
/// where it takes clicks.
pub fn at([x, y]: Point) -> Option<Seen> {
    let it = server();
    let (x, y) = (x.floor() as i16, y.floor() as i16);
    let asked = it.connection.translate_coordinates(it.root, it.root, x, y);
    let top = asked.ok()?.reply().ok()?.child;
    all().into_iter().find(|one| one.outer == top)
}

/// This program.
pub fn own() -> i64 {
    std::process::id().into()
}

/// The name of the file a program was started from.
fn program(pid: i64) -> Option<String> {
    let file = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    Some(file.file_name()?.to_str()?.to_lowercase())
}

/// The id of a program that has a window, else of its file.
pub fn app_id(pid: i64) -> Option<String> {
    let all = all();
    let its = all.iter().find(|one| one.pid == pid);
    its.map_or_else(|| program(pid), Seen::app_id)
}

fn pointer_now() -> Option<QueryPointerReply> {
    let x = server();
    x.connection.query_pointer(x.root).ok()?.reply().ok()
}

pub fn pointer() -> Point {
    let at = pointer_now().map_or([0, 0], |now| [now.root_x, now.root_y]);
    at.map(f64::from)
}

/// Whether one of these keys or buttons is down, whoever presses it.
pub fn holds(any: KeyButMask) -> bool {
    pointer_now().is_some_and(|now| u16::from(now.mask) & u16::from(any) != 0)
}

/// Where the mouse is, and whether one of its buttons is down: a click that has begun is not over.
pub fn mouse() -> (Point, bool) {
    let any = KeyButMask::from(u16::from(ButtonMask::M1 | ButtonMask::M3));
    pointer_now().map_or(([0.0; 2], false), |now| {
        let at = [now.root_x, now.root_y].map(f64::from);
        (at, now.mask & any != KeyButMask::default())
    })
}

/// The longest time between the two presses of a double click, as the toolkits have it.
pub fn double_click() -> Duration {
    Duration::from_millis(400)
}

/// The window at a place as the landing rules look at it. The server knows where a window lets
/// clicks through, so there is one only, and it takes them.
pub fn landings(point: Point) -> Vec<WindowAt> {
    let one = at(point).map(|one| WindowAt {
        pid: one.pid,
        app_id: one.app_id(),
        may_let_through: false,
        covers_display: false,
        system: one.is_system(),
    });
    one.into_iter().collect()
}

/// What of a window hides what is under it, for certain: nothing of one that is drawn fainter, and of
/// one whose pixels say themselves how much they cover only the part that its program calls opaque.
/// How faint a window manager draws windows of its own accord it tells nobody.
fn covering(one: &Seen, together: bool) -> Vec<Rect> {
    let x = server();
    let c = &x.connection;
    let shape = c.shape_get_rectangles(one.outer, SK::BOUNDING).ok();
    let sizes = [one.outer, one.window.0].map(|id| c.get_geometry(id).ok());
    let faint = [one.outer, one.window.0].map(|id| {
        c.get_property(
            false,
            id,
            x.atoms._NET_WM_WINDOW_OPACITY,
            AtomEnum::ANY,
            0,
            1,
        )
    });
    let opaque = property(c, one.window.0, x.atoms._NET_WM_OPAQUE_REGION);
    let [outer, own] = sizes.map(|asked| asked?.reply().ok());
    let faint = faint
        .into_iter()
        .filter_map(|asked| asked.ok()?.reply().ok());
    let mut faint = faint.filter_map(|got| got.value32()?.next());
    let shape = shape.and_then(|asked| asked.reply().ok());
    let (Some(outer), Some(own), Some(shape)) = (outer, own, shape) else {
        return Vec::new();
    };
    /// So many bits a pixel has that says how much it covers.
    const CLEAR: u8 = 32;
    if together && faint.any(|opacity| opacity != u32::MAX) {
        return Vec::new();
    }
    if !together || outer.depth != CLEAR {
        let parts = shape.rectangles.iter().map(|part| Rect {
            x: f64::from(outer.x) + f64::from(part.x),
            y: f64::from(outer.y) + f64::from(part.y),
            w: part.width.into(),
            h: part.height.into(),
        });
        return parts.collect();
    }
    let Some(inner) = inner(one.window) else {
        return Vec::new();
    };
    if own.depth != CLEAR {
        return vec![inner];
    }
    let opaque = opaque.and_then(|got| got.value32().map(Iterator::collect::<Vec<u32>>));
    let parts = opaque.unwrap_or_default();
    let parts = parts.as_chunks::<4>().0.iter().map(|part| {
        let [left, top, w, h] = part.map(f64::from);
        Rect {
            x: inner.x + left,
            y: inner.y + top,
            w,
            h,
        }
    });
    parts.filter_map(|part| shared(&part, &inner)).collect()
}

/// The parts of the windows of `apps` that show on the screen.
fn showing(apps: &[String], all: &[Seen]) -> Vec<Rect> {
    let mut over: Vec<Rect> = Vec::new();
    let mut shown = Vec::new();
    let together = is_composited();
    for one in all {
        if one.app_id().is_some_and(|app| apps.contains(&app)) {
            shown.extend(uncovered(one.rect, &over));
        // This app's own are left out of the picture: what is under them shows.
        } else if one.pid != own() {
            over.extend(covering(one, together));
        }
    }
    shown
}

pub struct Desktop;

impl Desk for Desktop {
    fn front(&self) -> Front {
        let all = all();
        let front = Window::front();
        let Some(place) = all.iter().position(|one| Some(one.window) == front) else {
            return Front::default();
        };
        let front = &all[place];
        let above = all[..place].iter().filter(|one| one.pid == front.pid);
        let above: Vec<u32> = above.map(|one| one.window.0).collect();
        Front {
            window: Some(front.named()),
            place: (front.kind != Kind::Desktop).then_some(front.rect),
            above: above.into_iter().rev().collect(),
        }
    }

    fn kept_out(&self, apps: &[String]) -> Vec<Rect> {
        match apps.is_empty() {
            true => Vec::new(),
            false => showing(apps, &all()),
        }
    }

    fn managers(&self, managers: &PasswordManagers) -> Vec<String> {
        let mut ids: Vec<String> = all().iter().filter_map(Seen::app_id).collect();
        ids.sort_unstable();
        ids.dedup();
        ids.retain(|id| managers.has_id(id));
        ids
    }

    fn displays(&self) -> Vec<Display> {
        displays::all()
    }

    fn pointer(&self) -> Point {
        pointer()
    }
}
