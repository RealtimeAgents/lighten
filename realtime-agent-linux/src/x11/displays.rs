//! The displays, as RandR's monitors: a number for each that stays while it is connected, and the
//! part of the screen it shows.

use ra_protocol::{Display, Rect};
use x11rb::connection::Connection;
use x11rb::protocol::randr::{ConnectionExt as _, MonitorInfo};
use x11rb::protocol::xproto::ConnectionExt as _;

use super::server;

/// The active monitors. The number of one is that of its name (`DP-1`) in the server, which
/// stays the same when others come and go.
fn monitors() -> Vec<MonitorInfo> {
    let x = server();
    let asked = x.connection.randr_get_monitors(x.root, true);
    let all = asked.ok().and_then(|asked| asked.reply().ok());
    all.map(|all| all.monitors).unwrap_or_default()
}

fn rect(monitor: &MonitorInfo) -> Rect {
    Rect {
        x: monitor.x.into(),
        y: monitor.y.into(),
        w: monitor.width.into(),
        h: monitor.height.into(),
    }
}

pub fn rect_of(id: u32) -> Option<Rect> {
    let all = monitors();
    all.iter().find(|one| one.name == id).map(rect)
}

pub fn all() -> Vec<Display> {
    let x = server();
    let mut all = monitors();
    // The server need not call one the main one.
    if !all.iter().any(|one| one.primary)
        && let Some(first) = all.first_mut()
    {
        first.primary = true;
    }
    let named = |one: &MonitorInfo| {
        let name = x.connection.get_atom_name(one.name).ok()?.reply().ok()?;
        String::from_utf8(name.name).ok()
    };
    all.iter()
        .map(|one| {
            let rect = rect(one);
            Display {
                id: one.name,
                origin: [rect.x, rect.y],
                size: [rect.w, rect.h],
                pixels: [one.width.into(), one.height.into()],
                main: one.primary,
                name: named(one),
            }
        })
        .collect()
}

/// The whole screen, which all displays share.
pub fn screen() -> Rect {
    let x = server();
    let root = x
        .connection
        .setup()
        .roots
        .iter()
        .find(|one| one.root == x.root);
    // As it is now, not as it was when the program connected.
    let now = x
        .connection
        .get_geometry(x.root)
        .ok()
        .and_then(|asked| asked.reply().ok());
    let known = root.map(|root| [root.width_in_pixels, root.height_in_pixels]);
    let [w, h] = now
        .map(|now| [now.width, now.height])
        .or(known)
        .expect("the root is one of its screens")
        .map(f64::from);
    Rect {
        x: 0.0,
        y: 0.0,
        w,
        h,
    }
}
