//! A display as the app's own windows stand on it.

use std::sync::atomic::{AtomicU32, Ordering};

use ra_protocol::Rect;
use ra_shell::overlay::Place;
use ra_shell::place::shared;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _};

use crate::x11::displays::rect_of;
use crate::x11::server;

/// How much larger than their numbers the toolkit draws lengths, on all displays alike. [`super::system::begin`]
/// says it once the toolkit is there.
pub static SCALE: AtomicU32 = AtomicU32::new(1);

pub fn place(id: u32) -> Option<Place> {
    let whole = rect_of(id)?;
    let x = server();
    let get = |name: u32| {
        let asked = x
            .connection
            .get_property(false, x.root, name, AtomEnum::CARDINAL, 0, 1024);
        let got = asked.ok()?.reply().ok()?;
        got.value32()
            .map(|all| all.map(f64::from).collect::<Vec<f64>>())
    };
    // One for each of the user's desktops.
    let on = get(x.atoms._NET_CURRENT_DESKTOP).and_then(|on| on.first().copied());
    let areas = get(x.atoms._NET_WORKAREA).unwrap_or_default();
    let area = areas.as_chunks::<4>().0.get(on.unwrap_or(0.0) as usize);
    let free = area.and_then(|area| {
        let area = Rect {
            x: area[0],
            y: area[1],
            w: area[2],
            h: area[3],
        };
        shared(&whole, &area)
    });
    Some(Place {
        whole,
        free: free.unwrap_or(whole),
        scale: SCALE.load(Ordering::Relaxed).into(),
    })
}
