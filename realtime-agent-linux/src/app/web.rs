//! A window with one of the app's pages in it, shown by the desktop's WebKitGTK.

use std::path::Path;

use gtk::gdk::WindowTypeHint;
use gtk::prelude::*;
use tao::dpi::PhysicalPosition;
use tao::event_loop::EventLoopWindowTarget;
use tao::platform::unix::{WindowBuilderExtUnix, WindowExtUnix};
use tao::window::{Icon, Window, WindowBuilder};
use wry::{WebContext, WebView, WebViewBuilderExtUnix};

use ra_desktop::system::PageWindow;
use ra_desktop::web::{self, Page, SCHEME};
use ra_protocol::Rect;
use ra_words::{Wording, say};

use super::system;
use crate::open;
use crate::x11::capture::is_composited;
use crate::x11::desktop;

/// What the addresses of the pages begin with, as WebKitGTK has them.
const HOST: &str = "ra://localhost/";

/// The window before there is a page in it, which has nothing to show yet.
fn builder(page: Page) -> WindowBuilder {
    let builder = web::window(page);
    if web::is_over(page) {
        return builder.with_skip_taskbar(true);
    }
    let icon = system::icon().ok();
    let icon = icon.and_then(|(pixels, side)| Icon::from_rgba(pixels, side, side).ok());
    builder.with_window_icon(icon)
}

pub struct Web {
    // Before the window it is in.
    view: WebView,
    window: Window,
    /// The server's number for the window.
    number: u32,
    /// It lies over all of the display and is clear but for a small part.
    is_veil: bool,
}

impl PageWindow for Web {
    type Window = desktop::Window;

    fn open<T>(
        page: Page,
        fragment: &str,
        events: &EventLoopWindowTarget<T>,
        context: &mut WebContext,
        folder: &Path,
        hear: impl Fn(String) + 'static,
    ) -> Result<Self, Wording> {
        let said = |why: String| say!("start.no_page_linux", why = why);
        let window = builder(page).build(events);
        let window = window.map_err(|error| said(error.to_string()))?;
        let gtk = window.gtk_window();
        if web::is_over(page) {
            // The big cursor is over everything, as a note that a program shows is. The others say nothing of
            // their kind: a "utility" is taken for a part of all the program's windows, and Xfce's window
            // manager puts the card as high as the cursor, over the task's text field.
            if page == Page::Cursor {
                gtk.set_type_hint(WindowTypeHint::Notification);
            }
            // No window manager gives it the keyboard.
            gtk.set_accept_focus(false);
            gtk.set_focus_on_map(false);
            gtk.stick();
        }
        // The server's window is made here; it is shown later.
        gtk.realize();
        let number = system::number(gtk);
        let number = number.ok_or_else(|| said("it has no window on the X server".into()))?;
        let files = folder.to_path_buf();
        let place = window.default_vbox().expect("it was not built without one");
        // The pages' scheme belongs to what the views share: the first one brings it for all.
        let is_known = context.is_custom_protocol_registered(SCHEME);
        let mut view = web::view(context, page, fragment, HOST, hear);
        if !is_known {
            view = view.with_custom_protocol(SCHEME.into(), move |_, asked| {
                web::answer(&files, &asked).map(Into::into)
            });
        }
        let view = view
            .build_gtk(place)
            .map_err(|error| said(error.to_string()))?;
        Ok(Self {
            view,
            window,
            number,
            is_veil: page == Page::Cursor,
        })
    }

    fn view(&self) -> &WebView {
        &self.view
    }

    fn frame(&self) -> &Window {
        &self.window
    }

    fn stands(&self, at: Option<&Rect>) {
        // What is clear is black where nothing draws the windows together: the user would see nothing of
        // the desktop.
        let at = at.filter(|_| !self.is_veil || is_composited());
        let Some(rect) = at else {
            return self.window.set_visible(false);
        };
        let gtk = self.window.gtk_window();
        let scale = f64::from(gtk.scale_factor());
        let size = [rect.w, rect.h].map(|side| (side / scale).round().max(1.0) as i32);
        gtk.set_size_request(size[0], size[1]);
        gtk.resize(size[0], size[1]);
        let place = PhysicalPosition::new(rect.x, rect.y);
        self.window.set_outer_position(place);
        self.window.set_visible(true);
    }

    fn pass_clicks(&self, pass: bool) {
        let gtk = self.window.gtk_window();
        let nowhere = gtk::cairo::Region::create();
        gtk.input_shape_combine_region(pass.then_some(&nowhere));
    }

    fn front(&self) {
        self.window.set_minimized(false);
        self.window.set_visible(true);
        self.window.set_focus();
        // The user asked for it: the window manager need not guess.
        let window = self.window();
        std::thread::spawn(move || open::raise(window));
    }

    fn window(&self) -> desktop::Window {
        desktop::Window(self.number)
    }
}
