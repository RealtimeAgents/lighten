//! Opens an app, a file or a page as the desktop's own menu and file manager do. The apps are
//! those of the menu: the `.desktop` files, which `gio launch` starts and `xdg-open` picks from.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use freedesktop_desktop_entry::{
    DesktopEntry, current_desktop, desktop_entries, get_languages_from_env,
};
use ra_shell::executor::{Opener, Opening};
use ra_shell::open_target::{App, Target, resolve, window_of};

use crate::settings::home;
use crate::x11::desktop::{self, Kind, Seen, Window};

pub struct Starter;

/// How long a program that was started has to show its window, which is then brought to the front.
const APP_SHOWS: Duration = Duration::from_secs(8);
/// A file or a page mostly goes to a program that runs, and may change nothing that can be seen
/// from here: the same page opened again.
const PAGE_SHOWS: Duration = Duration::from_secs(3);

/// An app of the menu.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub file: PathBuf,
    /// What it is called, first in the user's language.
    pub names: Vec<String>,
    /// What its windows may call their class, in small letters: what the file says of it, the file's
    /// own name, whole and its last part, and its program's.
    pub classes: Vec<String>,
    /// The file says it itself (`StartupWMClass`).
    pub says: bool,
}

impl Entry {
    /// What its windows most likely call themselves, before one was seen: what the file says, or else
    /// the name of its program.
    pub fn usual_class(&self) -> Option<String> {
        match self.says {
            true => self.classes.first(),
            false => self.classes.last(),
        }
        .cloned()
    }
}

/// None for what the menu does not show.
pub fn entry(one: &DesktopEntry, locales: &[String], desktops: &[String]) -> Option<Entry> {
    let on = |names: Option<Vec<&str>>| {
        names.map(|names| {
            names
                .iter()
                .any(|name| desktops.iter().any(|one| one == name))
        })
    };
    let shown = one.type_() == Some("Application")
        && !one.no_display()
        && !one.hidden()
        && on(one.only_show_in()) != Some(false)
        && on(one.not_show_in()) != Some(true);
    let own = one.name(locales).filter(|_| shown)?.into_owned();
    let program = one.exec().and_then(|line| line.split_whitespace().next());
    let program = program.map(|program| program.trim_matches('"'));
    let program = program.and_then(|program| Path::new(program).file_name()?.to_str());
    let id = one.id();
    let mut classes: Vec<String> = [
        one.startup_wm_class(),
        Some(id),
        id.rsplit('.').next(),
        program,
    ]
    .into_iter()
    .flatten()
    .filter(|class| !class.is_empty())
    .map(str::to_lowercase)
    .collect();
    let mut seen = Vec::new();
    classes.retain(|one| {
        !seen.contains(one) && {
            seen.push(one.clone());
            true
        }
    });
    let mut names = vec![own];
    // Models write the English name of an app whose menu entry is in another language.
    names.extend(one.desktop_entry("Name").map(String::from));
    names.dedup();
    Some(Entry {
        file: one.path.clone(),
        names,
        classes,
        says: one.startup_wm_class().is_some(),
    })
}

/// The files are read again after so long: an app may have been installed.
const FRESH: Duration = Duration::from_secs(20);

static ENTRIES: Mutex<Option<(Instant, Vec<Entry>)>> = Mutex::new(None);

/// The menu's apps.
pub fn entries() -> Vec<Entry> {
    let mut kept = ENTRIES.lock().expect("no holder panics");
    if let Some((_, all)) = kept.as_ref().filter(|(at, _)| at.elapsed() < FRESH) {
        return all.clone();
    }
    let locales = get_languages_from_env();
    let desktops = current_desktop().unwrap_or_default();
    let mut all: Vec<Entry> = Vec::new();
    let mut general: Vec<(String, usize)> = Vec::new();
    for one in desktop_entries(&locales) {
        // The user's own file for an app stands before the system's.
        let same = |other: &Entry| other.file.file_name() == one.path.file_name();
        if all.iter().any(same) {
            continue;
        }
        if let Some(made) = entry(&one, &locales, &desktops) {
            let kind = one.generic_name(&locales);
            general.extend(kind.map(|kind| (kind.to_lowercase(), all.len())));
            all.push(made);
        }
    }
    // "Web Browser" is the browser, where there is one.
    for (kind, at) in &general {
        if general.iter().filter(|(one, _)| one == kind).count() == 1 {
            all[*at].names.push(kind.clone());
        }
    }
    *kept = Some((Instant::now(), all.clone()));
    all
}

/// The app of the menu whose windows are of this class: the one that says so first.
fn of_class<'a>(all: &'a [Entry], class: &str) -> Option<&'a Entry> {
    let most = all.iter().map(|one| one.classes.len()).max().unwrap_or(0);
    let at = |place: usize| {
        let mut all = all.iter();
        all.find(move |one| one.classes.get(place).is_some_and(|one| one == class))
    };
    (0..most).find_map(at)
}

/// What the menu calls the app of this id.
pub fn menu_name(id: &str) -> Option<String> {
    of_class(&entries(), id)?.names.first().cloned()
}

/// Starts a program that goes on when this one ends, and says when it could not be.
fn started(name: &str, arguments: &[&str]) -> Result<(), String> {
    let child = Command::new(name)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let mut child = child.map_err(|error| format!("{name} did not start: {error}"))?;
    // Both hand over and end; what goes wrong is known at once, and a browser that `xdg-open`
    // itself becomes stays.
    let end = Instant::now() + Duration::from_secs(1);
    while Instant::now() < end {
        match child.try_wait() {
            Ok(Some(ended)) if ended.success() => return Ok(()),
            Ok(Some(ended)) => return Err(format!("{name} opened nothing: {ended}")),
            _ => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// What a file manager does on a double click, or with `app` given, on "Open with".
pub fn start(target: &str, app: Option<&str>) -> Result<(), String> {
    match app {
        Some(app) => started("gio", &["launch", app, target]),
        None => started("xdg-open", &[target]),
    }
}

/// The app of the menu that the desktop opens a file or a page with, where it says which.
fn opens_with<'a>(target: &Target, all: &'a [Entry]) -> Option<&'a Entry> {
    let asked = |about: &[&str]| {
        let said = Command::new("xdg-mime")
            .arg("query")
            .args(about)
            .output()
            .ok()?;
        let said = String::from_utf8(said.stdout).ok()?;
        Some(said.trim().to_string()).filter(|said| !said.is_empty())
    };
    let kind = match target {
        Target::App(_) => return None,
        Target::Web(address) => format!("x-scheme-handler/{}", address.split_once(':')?.0),
        Target::File(path) => asked(&["filetype", path.to_str()?])?,
    };
    let file = asked(&["default", &kind.to_lowercase()])?;
    all.iter().find(|one| one.file.ends_with(&file))
}

/// How long the window manager may take to bring a window to the front.
const COMES: Duration = Duration::from_millis(1000);

/// Brings a window to the front, and says whether it came.
pub fn raise(window: Window) -> bool {
    let end = Instant::now() + COMES;
    let mut asked = None::<Instant>;
    loop {
        if Window::front() == Some(window) {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        if asked.is_none_or(|asked| asked.elapsed() > COMES / 4) {
            asked = Some(Instant::now());
            window.activate();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Brings to the front what was opened, or says why the model does not find it there.
fn in_front(window: Window) -> Result<(), String> {
    if raise(window) {
        return Ok(());
    }
    let name = |one: Option<&Seen>| one.and_then(Seen::app_name).unwrap_or("a window".into());
    let all = desktop::all();
    let front = Window::front();
    Err(format!(
        "{} is open, but the window manager did not let it come to the front: {} keeps it",
        name(all.iter().find(|one| one.window == window)),
        name(all.iter().find(|one| Some(one.window) == front))
    ))
}

/// The windows there were before something was opened.
struct Before {
    front: Option<(Window, Option<String>)>,
    all: Vec<Window>,
}

fn front() -> Option<(Window, Option<String>)> {
    Window::front().map(|front| (front, front.title()))
}

impl Before {
    fn now() -> Self {
        Self {
            front: front(),
            all: desktop::all().iter().map(|one| one.window).collect(),
        }
    }

    /// Waits for the new window.
    fn await_window(&self, is_it: impl Fn(&Seen) -> bool, wait: Duration) -> Option<Seen> {
        let end = Instant::now() + wait;
        while Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
            let all = desktop::all();
            let its = |one: &&Seen| !one.is_system() && one.pid != desktop::own() && is_it(one);
            let new = all
                .iter()
                .filter(its)
                .find(|one| !self.all.contains(&one.window));
            // A window that was there may have been given the page, as a browser's is: it came to
            // the front, or was there and has another title.
            let given = || {
                let now = front().filter(|now| Some(now) != self.front.as_ref())?;
                all.iter().filter(its).find(|one| one.window == now.0)
            };
            if let Some(one) = new.or_else(given) {
                return Some(one.clone());
            }
        }
        None
    }
}

impl Opener for Starter {
    fn open(&self, what: &Opening) -> Result<Option<String>, String> {
        let all = entries();
        let apps: Vec<App> = all
            .iter()
            .map(|one| App {
                start: one.file.to_string_lossy().into_owned(),
                id: one.classes.first().cloned(),
                names: one.names.clone(),
            })
            .collect();
        let home = home().ok_or("HOME does not say where the user's folder is")?;
        let (target, within) = resolve(what.target, what.within, &apps, &home, Path::exists)?;
        let of = |app: &App| {
            let mut all = all.iter();
            all.find(|one| one.file == Path::new(&app.start))
        };
        let app = match &target {
            Target::App(app) => of(app),
            _ => within.as_ref().and_then(of),
        };
        let is_of = |one: &Seen, app: Option<&Entry>| {
            let class = one.app_id().unwrap_or_default();
            app.is_some_and(|app| of_class(&all, &class) == Some(app))
        };
        let is_its = |one: &Seen| is_of(one, app);
        if let (Target::App(_), Some(_)) = (&target, app) {
            // One that runs comes to the front, as it does from a taskbar.
            let its = desktop::all().into_iter();
            let its: Vec<Seen> = its
                .filter(|one| matches!(one.kind, Kind::Ordinary | Kind::Aside) && is_its(one))
                .collect();
            let windows: Vec<(u32, i64)> = its.iter().map(|one| (one.window.0, one.pid)).collect();
            if let Some(window) = window_of(&windows, what.prefer, what.window) {
                in_front(Window(window))?;
                let one = its.iter().find(|one| one.window.0 == window);
                return Ok(one.and_then(Seen::app_id));
            }
        }
        let before = Before::now();
        let within = within.as_ref().map(|app| app.start.as_str());
        let wait = match &target {
            Target::App(app) => {
                started("gio", &["launch", &app.start])?;
                APP_SHOWS
            }
            Target::File(path) => {
                start(&path.to_string_lossy(), within)?;
                PAGE_SHOWS
            }
            Target::Web(address) => {
                start(address, within)?;
                PAGE_SHOWS
            }
        };
        // Which app that is the desktop says. What only came meanwhile, such as a message's window,
        // is not what was opened: the next line of the reply would go to it.
        let app = app.or_else(|| opens_with(&target, &all));
        // One that does not run yet has to start first.
        let runs = desktop::all().iter().any(|one| is_of(one, app));
        let wait = if app.is_some() && !runs {
            APP_SHOWS
        } else {
            wait
        };
        let window = before.await_window(|one| is_of(one, app), wait);
        // A window manager may leave a new window behind the one the user works in.
        window.as_ref().map_or(Ok(()), |one| in_front(one.window))?;
        Ok(window.and_then(|one| one.app_id()))
    }
}
