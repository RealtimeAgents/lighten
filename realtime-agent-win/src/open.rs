//! Opens an app, a file or a page as the Start menu and Explorer do.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ra_shell::executor::{Opener, Opening};
use ra_shell::open_target::{App, Target, resolve, window_of};
use windows::Win32::UI::Shell::{
    FOLDERID_Profile, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    IsIconic, SW_RESTORE, SW_SHOWNORMAL, SetForegroundWindow, ShowWindow,
};
use windows::core::{HSTRING, PCWSTR};

use crate::apps::{apps, known};
use crate::desktop::{self, Window};
use crate::input;

pub struct Starter;

/// How long a program that was started has to show its window, which is then brought to the front.
const APP_SHOWS: Duration = Duration::from_secs(5);
/// A file or a page mostly goes to a program that runs, and may change nothing that can be seen
/// from here: the same page opened again.
const PAGE_SHOWS: Duration = Duration::from_secs(2);

pub fn home() -> Option<PathBuf> {
    known(&FOLDERID_Profile)
}

/// What Explorer starts an app by: one that is not in the Start menu is there by its file.
fn way(app: &App) -> String {
    match Path::new(&app.start).is_absolute() {
        true => app.start.clone(),
        false => format!("shell:AppsFolder\\{}", app.start),
    }
}

/// What Explorer does on a double click, or with `file` given, on "Open with".
pub fn start(target: &str, file: Option<&Path>) -> std::result::Result<(), String> {
    let target = HSTRING::from(target);
    // One quoted argument; a path has no quotes in it.
    let file = file.map(|file| HSTRING::from(format!("\"{}\"", file.display())));
    let mut how = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // It says what went wrong in place of showing it, and is done when it returns.
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        lpFile: PCWSTR(target.as_ptr()),
        lpParameters: file
            .as_ref()
            .map_or(PCWSTR::null(), |file| PCWSTR(file.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    input::take_the_floor();
    // SAFETY: the texts outlive the call.
    unsafe { ShellExecuteExW(&mut how) }
        .map_err(|error| format!("Windows did not open it: {}", error.message()))
}

/// The system notes who had the last input a moment after it was posted.
const COMES: Duration = Duration::from_millis(800);

/// Brings a window to the front, out of the taskbar if it is there, and says whether it came.
pub fn raise(window: Window) -> bool {
    // SAFETY: a window that is gone is not found, and nothing happens.
    unsafe {
        if IsIconic(window.handle()).as_bool() {
            let _ = ShowWindow(window.handle(), SW_RESTORE);
        }
    }
    let end = Instant::now() + COMES;
    let mut closed = false;
    loop {
        let front = Window::front();
        if front == Some(window) {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        if !closed && front.is_some_and(Window::is_panel) {
            closed = true;
            input::press_escape();
            // It leaves with a short animation.
            std::thread::sleep(Duration::from_millis(150));
        }
        input::take_the_floor();
        std::thread::sleep(Duration::from_millis(10));
        // SAFETY: as above.
        let _ = unsafe { SetForegroundWindow(window.handle()) };
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Brings to the front what was opened, or says why the model does not find it there.
fn in_front(window: Window) -> std::result::Result<(), String> {
    if raise(window) {
        return Ok(());
    }
    let name = |window: Window| desktop::app_name(window.pid()).unwrap_or("a window".into());
    let front = Window::front().map_or("another program".into(), name);
    Err(format!(
        "{} is open, but Windows did not let it come to the front: {front} keeps it",
        name(window)
    ))
}

/// The windows of an app, each with its process, front to back.
fn of_app(id: &str) -> Vec<(u32, i64)> {
    Window::all()
        .into_iter()
        .filter(|window| !window.is_system())
        .map(|window| (window.0, window.pid()))
        .filter(|(_, pid)| desktop::app_id(*pid).as_deref() == Some(id))
        .collect()
}

/// The windows there were before something was opened.
struct Before {
    front: Option<(Window, Option<String>)>,
    all: Vec<Window>,
}

impl Before {
    fn now() -> Self {
        Self {
            front: Window::front().map(|front| (front, front.title())),
            all: Window::all(),
        }
    }

    /// Waits for the new window.
    fn await_window(&self, is_it: impl Fn(&Window) -> bool, wait: Duration) -> Option<Window> {
        let end = Instant::now() + wait;
        while Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
            let new = Window::all()
                .into_iter()
                .find(|one| !self.all.contains(one) && !one.is_system() && is_it(one));
            // A window that was there may have been given the page, as a browser's is: it came to
            // the front, or was there and has another title.
            let given = || {
                let front = Window::front().filter(&is_it)?;
                (Some((front, front.title())) != self.front).then_some(front)
            };
            if let Some(window) = new.or_else(given) {
                return Some(window);
            }
        }
        None
    }
}

impl Opener for Starter {
    fn open(&self, what: &Opening) -> std::result::Result<Option<String>, String> {
        let apps = apps().map_err(|error| {
            format!(
                "Windows did not list the Start menu's apps: {}",
                error.message()
            )
        })?;
        let home = home().ok_or("Windows did not say where the user's folder is")?;
        let (target, within) = resolve(what.target, what.within, &apps, &home, Path::exists)?;
        let before = Before::now();
        let app = match (&target, &within) {
            (Target::App(app), _) => {
                // One that runs comes to the front, as it does from the taskbar.
                if let Some(id) = &app.id
                    && let Some(window) = window_of(&of_app(id), what.prefer, what.window)
                {
                    in_front(Window(window))?;
                    return Ok(Some(id.clone()));
                }
                start(&way(app), None)?;
                Some(app)
            }
            (Target::File(path), None) => {
                start(&path.to_string_lossy(), None)?;
                None
            }
            (Target::Web(address), None) => {
                start(address, None)?;
                None
            }
            (Target::File(path), Some(app)) => {
                start(&way(app), Some(path))?;
                Some(app)
            }
            (Target::Web(address), Some(app)) => {
                start(&way(app), Some(Path::new(address)))?;
                Some(app)
            }
        };
        let id = app.and_then(|app| app.id.clone());
        let is_it = |window: &Window| match &id {
            Some(id) => desktop::app_id(window.pid()).as_ref() == Some(id),
            // Not the small bar that an input method shows as soon as there is a field to write in.
            None => window.is_ordinary(),
        };
        let wait = match target {
            Target::App(_) => APP_SHOWS,
            Target::File(_) | Target::Web(_) => PAGE_SHOWS,
        };
        let window = before.await_window(is_it, wait);
        // One that this program started may not go to the front by itself.
        window.map_or(Ok(()), in_front)?;
        Ok(window
            .and_then(|window| desktop::app_id(window.pid()))
            .or(id))
    }
}
