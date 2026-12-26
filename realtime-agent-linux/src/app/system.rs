//! What the pages ask of the desktop itself: starting with the user's session, its file manager,
//! its apps and its languages; and that the app runs once.

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use gtk::gio;
use gtk::prelude::*;
use ra_desktop::system::{AT_LOGIN, HANDOVER};
use ra_desktop::tray::Choice;
use ra_words::{Wording, say};
use serde_json::{Value, json};

use super::place::SCALE;
use crate::open;
use crate::settings::{home, local_folder};
use crate::x11::{self, desktop};

/// The name of the app's file in the menu, without its ending.
pub const NAME: &str = "lighten";

/// Before the app makes its first window: the X server, the toolkit, and how large it draws.
pub fn begin() -> Result<(), Wording> {
    x11::open()?;
    gtk::init().map_err(|error| format!("the desktop's toolkit does not start: {error}"))?;
    let display = gtk::gdk::Display::default();
    let scale = display.and_then(|display| Some(display.monitor(0)?.scale_factor()));
    let scale = scale.and_then(|scale| u32::try_from(scale).ok());
    SCALE.store(scale.unwrap_or(1).max(1), Ordering::Relaxed);
    Ok(())
}

/// The server's number for a window of the toolkit's, once it has one.
pub fn number(window: &impl IsA<gtk::Widget>) -> Option<u32> {
    let window = window.window()?.downcast::<gdkx11::X11Window>().ok()?;
    u32::try_from(window.xid()).ok()
}

/// The app's icon: red, green, blue and how much each pixel covers, and how many there are a side.
pub fn icon() -> Result<(Vec<u8>, u32), String> {
    let file = include_bytes!("../../resources/lighten-128.png");
    let read = gtk::gdk_pixbuf::PixbufLoader::new();
    let read = read
        .write(file)
        .and_then(|()| read.close())
        .map(|()| read.pixbuf());
    let icon = read.map_err(|error| error.to_string())?;
    let icon = icon.and_then(|icon| icon.add_alpha(false, 0, 0, 0).ok());
    let icon = icon.ok_or("the icon does not read")?;
    let (side, row) = (icon.width() as usize, icon.rowstride() as usize);
    let bytes = icon.read_pixel_bytes();
    let rows = bytes.chunks(row).take(side);
    Ok((
        rows.flat_map(|row| row[..4 * side].to_vec()).collect(),
        side as u32,
    ))
}

// Starting with the user's session.

/// `~/.config/autostart/lighten.desktop`, where every desktop looks.
fn at_login() -> Result<PathBuf, String> {
    let set = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let folder = set.filter(|path| path.is_absolute());
    let folder = folder.or_else(|| Some(home()?.join(".config")));
    let folder = folder.ok_or("HOME does not say where the user's folder is")?;
    Ok(folder.join("autostart").join(format!("{NAME}.desktop")))
}

/// `login.get`.
pub fn login() -> Value {
    let on = at_login().is_ok_and(|file| file.exists());
    json!({"on": on, "needs_approval": false})
}

pub fn set_login(on: bool) -> Result<(), Wording> {
    let file = at_login()?;
    let done = match on {
        true => {
            let program = program()?;
            let text = format!(
                "[Desktop Entry]\nType=Application\nName=Lighten\nIcon={NAME}\n\
                 Exec=\"{}\" {AT_LOGIN}\n",
                program.display()
            );
            let folder = file.parent().expect("it is in one");
            std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&file, text))
        }
        false if !file.exists() => Ok(()),
        false => std::fs::remove_file(&file),
    };
    done.map_err(|error| format!("{}: {error}", file.display()).into())
}

/// The file the user starts: an AppImage is one that holds the program.
pub fn program() -> Result<PathBuf, String> {
    match std::env::var_os("APPIMAGE") {
        Some(image) => Ok(image.into()),
        None => std::env::current_exe().map_err(|error| error.to_string()),
    }
}

// Files, apps and languages.

/// Shows a file in its folder, or a folder.
pub fn reveal(path: &Path) -> Result<(), String> {
    let folder = match path.is_dir() {
        true => path,
        false if selected(path).is_ok() => return Ok(()),
        false => path.parent().unwrap_or(path),
    };
    open::start(&folder.to_string_lossy(), None)
}

/// Has the desktop's file manager open the folder with the file selected. Not every desktop has one
/// that can.
fn selected(file: &Path) -> Result<(), gtk::glib::Error> {
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
    let files = vec![gio::File::for_path(file).uri().to_string()];
    let manager = "org.freedesktop.FileManager1";
    bus.call_sync(
        Some(manager),
        "/org/freedesktop/FileManager1",
        manager,
        "ShowItems",
        Some(&(files, "").to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        3_000,
        gio::Cancellable::NONE,
    )
    .map(drop)
}

/// The toolkit's own folder picker, open at `from` where that is there; none when the user cancelled. It
/// is asked for on another thread than the one with the windows.
pub fn choose_folder(from: &Path) -> Result<Option<PathBuf>, Wording> {
    let (tell, told) = channel();
    let from = from.to_path_buf();
    gtk::glib::MainContext::default().invoke(move || {
        let dialog = gtk::FileChooserDialog::with_buttons(
            Some(&say!("choose.folder").shown()),
            None::<&gtk::Window>,
            gtk::FileChooserAction::SelectFolder,
            &[
                (&say!("choose.cancel").shown(), gtk::ResponseType::Cancel),
                (&say!("choose.use").shown(), gtk::ResponseType::Ok),
            ],
        );
        dialog.set_modal(true);
        dialog.set_keep_above(true);
        if from.is_dir() {
            dialog.set_current_folder(&from);
        }
        let chosen = (dialog.run() == gtk::ResponseType::Ok).then(|| dialog.filename());
        // SAFETY: nothing of it is used after this.
        unsafe { dialog.destroy() };
        let _ = tell.send(chosen.flatten());
    });
    told.recv().map_err(|_| "the app's windows are gone".into())
}

/// The toolkit's own picker with all apps of the menu; none when the user cancelled. It is asked
/// for on another thread than the one with the windows.
pub fn choose_app() -> Result<Value, Wording> {
    let (tell, told) = channel();
    gtk::glib::MainContext::default().invoke(move || {
        let dialog = gtk::Dialog::with_buttons(
            Some(&say!("choose.title").shown()),
            None::<&gtk::Window>,
            gtk::DialogFlags::MODAL,
            &[
                (&say!("choose.cancel").shown(), gtk::ResponseType::Cancel),
                (&say!("choose.use").shown(), gtk::ResponseType::Ok),
            ],
        );
        dialog.set_default_size(420, 480);
        let list = gtk::AppChooserWidget::new("application/octet-stream");
        list.set_show_all(true);
        dialog.content_area().pack_start(&list, true, true, 0);
        dialog.show_all();
        let chosen = (dialog.run() == gtk::ResponseType::Ok).then(|| list.app_info());
        // SAFETY: nothing of it is used after this.
        unsafe { dialog.destroy() };
        let chosen = chosen.flatten().and_then(|app| app.id());
        let _ = tell.send(chosen.map(String::from));
    });
    let chosen = told.recv().map_err(|_| "the app's windows are gone")?;
    let Some(file) = chosen else {
        return Ok(json!({"app": null}));
    };
    let mut entries = open::entries().into_iter();
    let named = |one: &open::Entry| {
        one.file
            .file_name()
            .is_some_and(|name| name == file.as_str())
    };
    let entry = entries
        .find(named)
        .ok_or_else(|| say!("choose.no_program"))?;
    // One that runs says itself what its windows are called; else it is what its file says, or
    // the name of its program.
    let mut running = desktop::all().into_iter().filter_map(|one| one.app_id());
    let id = running
        .find(|id| entry.classes.contains(id))
        .or(entry.usual_class());
    Ok(json!({"app": {"id": id, "name": entry.names.first()}}))
}

/// The user's languages, the one they like best first, as the web writes them.
pub fn languages() -> Vec<String> {
    let set = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let list = set("LANGUAGE").unwrap_or_default();
    let one = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(set);
    tags(&list, &one.unwrap_or_default())
}

/// `zh_CN.UTF-8` is `zh-CN`; `C` is no language.
pub fn tags(list: &str, one: &str) -> Vec<String> {
    let all = list.split(':').chain([one]);
    let mut tags: Vec<String> = all
        .filter_map(|name| name.split(['.', '@']).next())
        .filter(|name| !["", "C", "POSIX"].contains(name))
        .map(|name| name.replace('_', "-"))
        .collect();
    let mut seen = Vec::new();
    tags.retain(|tag| {
        !seen.contains(tag) && {
            seen.push(tag.clone());
            true
        }
    });
    tags
}

// The app runs once.

/// What starting the app again asks of the one that runs, for a desktop whose panel shows no icons
/// of programs. Without one of these it opens Settings.
pub const ASKS: [(&str, Choice); 3] = [
    ("--start", Choice::Start),
    ("--stop", Choice::Stop),
    ("--quit", Choice::Quit),
];

/// Held for as long as the app runs: whoever starts it again wakes this one in its place.
pub struct Only {
    _lock: File,
}

fn place() -> Option<PathBuf> {
    let own = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let folder = own.or_else(|| local_folder().ok())?;
    std::fs::create_dir_all(&folder).ok()?;
    Some(folder.join(NAME))
}

impl Only {
    /// None when the app runs already, which then does what this start asks, or when it does not run and
    /// is only asked to stop or to quit. With `after`, the one
    /// that runs is ending, and is waited for.
    pub fn new(after: bool, woken: impl Fn(Option<Choice>) + Send + 'static) -> Option<Self> {
        let asked = ASKS
            .iter()
            .find(|(flag, _)| std::env::args().any(|one| one == *flag));
        let place = place()?;
        let socket = place.with_extension("socket");
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(place.with_extension("lock"));
        let lock = lock.ok()?;
        let end = Instant::now() + if after { HANDOVER } else { Duration::ZERO };
        // SAFETY: it takes an open file and two flags. The system gives the lock back when the
        // program ends, however it does.
        while unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            if Instant::now() >= end {
                let other = UnixStream::connect(socket);
                let asked = asked.map_or("", |(flag, _)| flag);
                let _ = other.and_then(|mut other| other.write_all(asked.as_bytes()));
                return None;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if let Some((_, Choice::Stop | Choice::Quit)) = asked {
            return None;
        }
        // One that a killed app left.
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).ok()?;
        std::thread::spawn(move || {
            for mut other in listener.incoming().flatten() {
                let mut asked = String::new();
                if other.read_to_string(&mut asked).is_ok() {
                    let choice = ASKS.iter().find(|(flag, _)| *flag == asked);
                    woken(choice.map(|(_, choice)| *choice));
                }
            }
        });
        Some(Self { _lock: lock })
    }
}

/// Tells the user why the app cannot go on, where none of its own windows can.
pub fn tell(why: &Wording) {
    eprintln!("Lighten: {}", why.shown());
    if !gtk::is_initialized_main_thread() && gtk::init().is_err() {
        return;
    }
    let dialog = gtk::MessageDialog::new(
        None::<&gtk::Window>,
        gtk::DialogFlags::MODAL,
        gtk::MessageType::Warning,
        gtk::ButtonsType::Ok,
        &why.shown(),
    );
    dialog.set_title("Lighten");
    dialog.run();
    // SAFETY: nothing of it is used after this.
    unsafe { dialog.destroy() };
}
