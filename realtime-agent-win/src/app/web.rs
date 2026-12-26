//! A window with one of the app's pages in it, shown by the WebView2 that Windows has.

use std::path::Path;

use tao::dpi::{PhysicalPosition, PhysicalSize};
use tao::event_loop::EventLoopWindowTarget;
use tao::platform::windows::{IconExtWindows, WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Icon, Window, WindowBuilder};
use wry::{WebContext, WebView};

use ra_desktop::system::PageWindow;
use ra_desktop::web::{self, Page, SCHEME};
use ra_protocol::Rect;
use ra_words::{Wording, say};

use super::ICON;
use crate::{desktop, open};

/// The window before there is a page in it, which has nothing to show yet.
fn builder(page: Page) -> WindowBuilder {
    // The agent's pictures of the screen never have the app itself in them.
    let builder = web::window(page).with_content_protection(true);
    if !web::is_over(page) {
        return builder.with_window_icon(Icon::from_resource(ICON, None).ok());
    }
    builder
        // On from the first moment, but nowhere to be seen ([`AWAY`]): shown anew, a
        // window takes the keyboard from the program the agent works in.
        .with_visible(true)
        // The library shows it before it moves it there.
        .with_position(AWAY)
        .with_undecorated_shadow(false)
        .with_resizable(false)
        .with_skip_taskbar(true)
}

/// Where no display is: the place Windows itself gives to windows that are not shown.
const AWAY: PhysicalPosition<i32> = PhysicalPosition::new(-32_000, -32_000);

/// What the addresses of the pages begin with, as WebView2 has them.
const HOST: &str = "http://ra.localhost/";

pub struct Web {
    // Before the window it is in.
    view: WebView,
    window: Window,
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
        let said = |why: String| say!("start.no_webview", why = why);
        let window = builder(page).build(events);
        let window = window.map_err(|error| said(error.to_string()))?;
        let files = folder.to_path_buf();
        let view = web::view(context, page, fragment, HOST, hear)
            .with_custom_protocol(SCHEME.into(), move |_, asked| {
                web::answer(&files, &asked).map(Into::into)
            })
            .with_hotkeys_zoom(false)
            .build(&window)
            .map_err(|error| said(error.to_string()))?;
        Ok(Self { view, window })
    }

    fn view(&self) -> &WebView {
        &self.view
    }

    fn frame(&self) -> &Window {
        &self.window
    }

    fn stands(&self, at: Option<&Rect>) {
        let Some(rect) = at else {
            return self.window.set_outer_position(AWAY);
        };
        let place = PhysicalPosition::new(rect.x, rect.y);
        self.window.set_outer_position(place);
        self.window
            .set_inner_size(PhysicalSize::new(rect.w, rect.h));
    }

    fn pass_clicks(&self, pass: bool) {
        // It fails only for a system without such windows.
        let _ = self.window.set_ignore_cursor_events(pass);
    }

    /// The library's own way would press Alt when the system refuses: a key of the user's to the
    /// session, and one for the program in front.
    fn front(&self) {
        self.window.set_minimized(false);
        self.window.set_visible(true);
        open::raise(self.window());
    }

    fn window(&self) -> desktop::Window {
        desktop::Window(self.window.hwnd() as usize as u32)
    }
}
