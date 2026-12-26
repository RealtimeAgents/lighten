//! What the windows with the app's pages in them have in common, on whichever system
//! ([`crate::system::PageWindow`]).

use std::path::{Path, PathBuf};

use ra_shell::serve;
pub use ra_shell::serve::Page;
use ra_words::{Wording, say};
use tao::dpi::{LogicalSize, PhysicalSize};
use tao::window::WindowBuilder;
use wry::http::{Request, Response, StatusCode, header};
use wry::{WebContext, WebViewBuilder};

/// The scheme of the pages' addresses, `ra://localhost/…`.
pub const SCHEME: &str = "ra";

pub fn title(page: Page) -> String {
    match page {
        Page::Setup => say!("window.setup_windows").shown(),
        Page::Settings => say!("window.settings").shown(),
        Page::Card | Page::Cursor | Page::Avatar | Page::Live => "Lighten".into(),
    }
}

/// Whether it is one of those that stand over other programs' windows and never have the keyboard:
/// clear but for what they show.
pub fn is_over(page: Page) -> bool {
    page.is_small() || page == Page::Live
}

/// The window of a page before there is a page in it, which has nothing to show yet.
pub fn window(page: Page) -> WindowBuilder {
    let builder = WindowBuilder::new()
        .with_visible(false)
        .with_title(title(page));
    match page {
        Page::Setup => builder
            .with_inner_size(LogicalSize::new(760.0, 640.0))
            .with_resizable(false),
        Page::Settings => builder
            .with_inner_size(LogicalSize::new(860.0, 640.0))
            .with_min_inner_size(LogicalSize::new(720.0, 480.0)),
        Page::Card | Page::Cursor | Page::Avatar | Page::Live => builder
            .with_inner_size(PhysicalSize::new(1, 1))
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top(true)
            // A click on it takes the keyboard from no program.
            .with_focusable(false)
            .with_focused(false),
    }
}

/// The view of a page, with nothing yet that answers for [`SCHEME`]. `host` is what the addresses of
/// that scheme begin with in the system's web view, which goes nowhere else.
pub fn view<'a>(
    context: &'a mut WebContext,
    page: Page,
    fragment: &str,
    host: &'static str,
    hear: impl Fn(String) + 'static,
) -> WebViewBuilder<'a> {
    let mut address = format!("{SCHEME}://localhost/{}", page.file());
    if !fragment.is_empty() {
        address = format!("{address}#{fragment}");
    }
    let clear = is_over(page);
    WebViewBuilder::new_with_web_context(context)
        .with_id(page.file())
        .with_ipc_handler(move |message| hear(message.into_body()))
        .with_navigation_handler(move |to| to.starts_with(host))
        .with_transparent(clear)
        .with_focused(!clear)
        .with_devtools(cfg!(debug_assertions))
        .with_url(address)
}

/// The file a page asked for.
pub fn answer(folder: &Path, asked: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let (status, kind, body) = match serve::read(folder, asked.uri().path()) {
        Some((kind, body)) => (StatusCode::OK, kind, body),
        None => (StatusCode::NOT_FOUND, "text/plain", Vec::new()),
    };
    let made = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, kind)
        .body(body);
    made.expect("the header is one of the above")
}

/// What comes with the app lies beside the program.
pub fn beside(name: &str) -> Result<PathBuf, String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    Ok(program.with_file_name(name))
}

pub fn folder() -> Result<PathBuf, Wording> {
    let folder = beside("pages")?;
    match folder.join(Page::Settings.file()).is_file() {
        true => Ok(folder),
        false => {
            let folder = folder.display().to_string();
            Err(say!("start.no_pages", folder = folder))
        }
    }
}
