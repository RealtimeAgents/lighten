//! The small light by the pointer while the app is on and does no task: a window that no click and
//! none of the agent's pictures meets, moved on a thread of its own.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use ra_desktop::glow::{FROM_TIP, SIDE, light};
use x11rb::connection::Connection;
use x11rb::protocol::shape::{ConnectionExt as _, SK, SO};
use x11rb::protocol::xproto::{
    ClipOrdering, ColormapAlloc, ConfigureWindowAux, ConnectionExt as _, CreateGCAux,
    CreateWindowAux, ImageFormat, StackMode, VisualClass, WindowClass,
};
use x11rb::rust_connection::RustConnection;

use crate::x11::capture::is_composited;
use crate::x11::{connect, desktop};

/// 60 times a second.
const EVERY: Duration = Duration::from_millis(16);

pub struct Glow {
    over: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Glow {
    /// None where nothing draws the windows together: it would be a black square. The app does
    /// without.
    pub fn show() -> Option<Self> {
        let (connection, window) = is_composited().then(window).flatten()?;
        let over = Arc::new(AtomicBool::new(false));
        let ends = over.clone();
        let thread = std::thread::spawn(move || {
            let mut last = None;
            while !ends.load(Ordering::Acquire) {
                let at = desktop::pointer();
                if last.replace(at) != Some(at) {
                    follow(&connection, window, at.map(|side| side as i32));
                }
                std::thread::sleep(EVERY);
            }
        });
        Some(Self {
            over,
            thread: Some(thread),
        })
    }
}

impl Drop for Glow {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Release);
        // Its window goes with its connection to the server.
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn window() -> Option<(RustConnection, u32)> {
    let (x, number) = connect().ok()?;
    let screen = &x.setup().roots[number];
    let root = screen.root;
    let clear = screen.allowed_depths.iter().find(|one| one.depth == 32)?;
    let mut visuals = clear.visuals.iter();
    let visual = visuals
        .find(|one| one.class == VisualClass::TRUE_COLOR)?
        .visual_id;
    let [colours, window, pixels, pen] = [(); 4].map(|()| x.generate_id().ok());
    let (colours, window, pixels, pen) = (colours?, window?, pixels?, pen?);
    let side = SIDE as u16;
    x.create_colormap(ColormapAlloc::NONE, colours, root, visual)
        .ok()?;
    x.create_pixmap(32, pixels, root, side, side).ok()?;
    x.create_gc(pen, pixels, &CreateGCAux::new()).ok()?;
    x.put_image(
        ImageFormat::Z_PIXMAP,
        pixels,
        pen,
        side,
        side,
        0,
        0,
        0,
        32,
        &light(),
    )
    .ok()?;
    let about = CreateWindowAux::new()
        .background_pixmap(pixels)
        .border_pixel(0)
        .colormap(colours)
        .override_redirect(1);
    x.create_window(
        32,
        window,
        root,
        -100,
        -100,
        side,
        side,
        0,
        WindowClass::INPUT_OUTPUT,
        visual,
        &about,
    )
    .ok()?;
    // It takes no click anywhere.
    x.shape_rectangles(
        SO::SET,
        SK::INPUT,
        ClipOrdering::UNSORTED,
        window,
        0,
        0,
        &[],
    )
    .ok()?;
    x.map_window(window).ok()?.check().ok()?;
    Some((x, window))
}

fn follow(x: &RustConnection, window: u32, [px, py]: [i32; 2]) {
    let to = ConfigureWindowAux::new()
        .x(px + FROM_TIP[0] - SIDE / 2)
        .y(py + FROM_TIP[1] - SIDE / 2)
        // Another program's window may have come over it.
        .stack_mode(StackMode::ABOVE);
    let _ = x.configure_window(window, &to);
    let _ = x.flush();
}
