//! The windows on the desktop, front to back, and the programs they belong to. A program's id is
//! its file's name in small letters (`chrome.exe`): it is what every list of apps can be written
//! with, for programs from the Store too.

use std::path::Path;
use std::time::Duration;

use ra_protocol::{Display, Frontmost, Point, Rect, Window as FrontWindow};
use ra_shell::frames::{Desk, Front};
use ra_shell::landing::WindowAt;
use ra_shell::place::uncovered;
use ra_shell::privacy::PasswordManagers;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWINDOWATTRIBUTE, DwmGetWindowAttribute,
};
use windows::Win32::Storage::FileSystem::{
    FILE_VER_GET_LOCALISED, FILE_VER_GET_NEUTRAL, GET_FILE_VERSION_INFO_FLAGS,
    GetFileVersionInfoExW, GetFileVersionInfoSizeExW, VerQueryValueW,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetDoubleClickTime, VIRTUAL_KEY, VK_LBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DC_HASDEFID, DM_GETDEFID, EnumChildWindows, EnumWindows, GA_ROOT, GW_OWNER, GWL_EXSTYLE,
    GWL_STYLE, GetAncestor, GetClassNameW, GetCursorPos, GetDlgItem, GetForegroundWindow,
    GetLayeredWindowAttributes, GetWindow, GetWindowDisplayAffinity, GetWindowLongPtrW,
    GetWindowRect, GetWindowThreadProcessId, InternalGetWindowText, IsIconic, IsWindowVisible,
    SMTO_ABORTIFHUNG, SendMessageTimeoutW, WDA_EXCLUDEFROMCAPTURE, WS_CAPTION, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WindowFromPoint,
};
use windows::core::{BOOL, HSTRING, PWSTR, w};

use crate::displays;

/// A top-level window. Its number is what a frame and an action call it by: a handle has no more
/// than 32 bits that count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window(pub u32);

impl From<HWND> for Window {
    fn from(window: HWND) -> Self {
        Self(window.0 as usize as u32)
    }
}

/// The windows of the system's own that belong to no app under them: menus, tips, the taskbar.
const SYSTEM_CLASSES: [&str; 5] = [
    "#32768",
    "tooltips_class32",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "NotifyIconOverflowWindow",
];
/// The desktop itself, one window across all displays: it is in front while no other is.
const DESKTOP: [&str; 2] = ["Progman", "WorkerW"];
/// A Store app's window belongs to a host program; the app's own is inside it.
const STORE_HOST: &str = "ApplicationFrameWindow";
const STORE_APP: &str = "Windows.UI.Core.CoreWindow";
/// Windows' own dialogs: messages, those to open and save a file, and what programs make in that way.
const DIALOG: &str = "#32770";

impl Window {
    pub fn handle(self) -> HWND {
        // The system extends a handle's 32 bits by their sign.
        HWND(self.0 as i32 as isize as *mut _)
    }

    pub fn front() -> Option<Self> {
        // SAFETY: it takes nothing; no window has the keyboard while one is being switched to.
        let front = unsafe { GetForegroundWindow() };
        (!front.is_invalid()).then(|| front.into())
    }

    /// The one that a click at a place goes to. What lets clicks through is not it.
    pub fn under([x, y]: Point) -> Self {
        let at = POINT {
            x: x.floor() as i32,
            y: y.floor() as i32,
        };
        // SAFETY: it takes a place; a handle of none belongs to no program.
        Self::from(unsafe { WindowFromPoint(at) }).whole()
    }

    /// The top-level window that a window is in. A page in one of the app's own is made of windows
    /// of WebView2's program.
    pub fn whole(self) -> Self {
        // SAFETY: a handle that is gone gives none.
        unsafe { GetAncestor(self.handle(), GA_ROOT) }.into()
    }

    /// Those that can be seen, the topmost first.
    pub fn all() -> Vec<Self> {
        let mut all: Vec<HWND> = Vec::new();
        // SAFETY: the callback is called before this returns, with the vector's own address.
        let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut all as isize)) };
        all.into_iter()
            .map(Self::from)
            .filter(|window| window.is_shown())
            .collect()
    }

    fn is_shown(self) -> bool {
        // One on another virtual desktop, or a Store app at rest, is "visible" but cloaked.
        // SAFETY: a handle whose window is gone gives false or an error.
        let shown = unsafe {
            IsWindowVisible(self.handle()).as_bool() && !IsIconic(self.handle()).as_bool()
        };
        let cloaked = self.attribute::<u32>(DWMWA_CLOAKED);
        shown && cloaked.is_none_or(|cloaked| cloaked == 0)
    }

    fn attribute<T: Default>(self, which: DWMWINDOWATTRIBUTE) -> Option<T> {
        let mut value = T::default();
        // SAFETY: the callers name the type the attribute has, and its size goes with it.
        unsafe {
            let into = (&raw mut value).cast();
            DwmGetWindowAttribute(self.handle(), which, into, size_of::<T>() as u32).ok()?;
        }
        Some(value)
    }

    /// Where it is seen: without the invisible edge the system puts around a window to drag it by.
    pub fn rect(self) -> Rect {
        let rect = self
            .attribute::<RECT>(DWMWA_EXTENDED_FRAME_BOUNDS)
            .unwrap_or_else(|| {
                let mut rect = RECT::default();
                // SAFETY: it writes one rectangle; that of a window that is gone stays empty.
                let _ = unsafe { GetWindowRect(self.handle(), &mut rect) };
                rect
            });
        displays::rect(&rect)
    }

    pub fn title(self) -> Option<String> {
        let mut text = [0; 512];
        // The system answers itself, whoever's window it is. `GetWindowTextW` asks a window of this
        // program for it, on the thread that made it: that thread waits for the frames' to end
        // when the app quits, and the frames' would wait for its answer.
        // SAFETY: it writes at most the buffer.
        let length = unsafe { InternalGetWindowText(self.handle(), &mut text) };
        (length > 0).then(|| String::from_utf16_lossy(&text[..length as usize]))
    }

    pub fn class(self) -> String {
        let mut text = [0; 128];
        // SAFETY: it writes at most the buffer.
        let length = unsafe { GetClassNameW(self.handle(), &mut text) };
        String::from_utf16_lossy(&text[..length.max(0) as usize])
    }

    /// The button that Enter presses in it, when it is a dialog of the kind that Windows itself makes.
    pub fn default_button(self) -> Option<Self> {
        if self.class() != DIALOG {
            return None;
        }
        let mut said = 0;
        // SAFETY: the message asks a question and changes nothing, and the wait has an end; a number
        // that no button has gives an error.
        unsafe {
            SendMessageTimeoutW(
                self.handle(),
                DM_GETDEFID,
                WPARAM(0),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                100,
                Some(&mut said),
            );
            let [number, has] = [said & 0xFFFF, said >> 16 & 0xFFFF];
            if has as u32 != DC_HASDEFID {
                return None;
            }
            GetDlgItem(Some(self.handle()), number as i32).ok()
        }
        .map(Self::from)
    }

    /// The thread that reads its input.
    pub fn thread(self) -> u32 {
        // SAFETY: 0 for a window that is gone.
        unsafe { GetWindowThreadProcessId(self.handle(), None) }
    }

    fn process(self) -> u32 {
        let mut pid = 0;
        // SAFETY: it writes one number, none for a window that is gone.
        unsafe { GetWindowThreadProcessId(self.handle(), Some(&mut pid)) };
        pid
    }

    /// The program whose window it is: for a Store app's, the app and not its host.
    pub fn pid(self) -> i64 {
        let host = self.process();
        if self.class() == STORE_HOST {
            let mut inside: Vec<HWND> = Vec::new();
            // SAFETY: as in `all`.
            let _ = unsafe {
                let all = LPARAM(&raw mut inside as isize);
                EnumChildWindows(Some(self.handle()), Some(collect), all)
            };
            let app = inside.into_iter().map(Self::from);
            let app = app.filter(|one| one.class() == STORE_APP);
            if let Some(pid) = app.map(Self::process).find(|pid| *pid != host) {
                return pid.into();
            }
        }
        host.into()
    }

    fn style(self) -> u32 {
        // SAFETY: it reads one number of a window, 0 of one that is gone.
        unsafe { GetWindowLongPtrW(self.handle(), GWL_EXSTYLE) as u32 }
    }

    /// Every click goes to what is under it.
    fn is_glass(self) -> bool {
        let all = WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0;
        self.style() & all == all
    }

    /// Each of its pixels says itself how much of it is seen, and one that is not seen lets a
    /// click through.
    fn may_let_through(self) -> bool {
        // SAFETY: it reads nothing here; it fails for a window drawn with its own transparency.
        self.style() & WS_EX_LAYERED.0 != 0
            && unsafe { GetLayeredWindowAttributes(self.handle(), None, None, None) }.is_err()
    }

    /// No picture of the screen has it, as this app's own: what is under it is in the picture.
    fn is_left_out(self) -> bool {
        let mut affinity = 0;
        // SAFETY: it writes one number, for any program's window.
        unsafe { GetWindowDisplayAffinity(self.handle(), &mut affinity) }.is_ok()
            && affinity == WDA_EXCLUDEFROMCAPTURE.0
    }

    /// An app's window as the taskbar lists them: with a title bar, and no dialog, menu or palette
    /// of another one.
    pub fn is_ordinary(self) -> bool {
        // SAFETY: each reads a number or a handle, none of a window that is gone.
        let (style, owner) = unsafe {
            (
                GetWindowLongPtrW(self.handle(), GWL_STYLE) as u32,
                GetWindow(self.handle(), GW_OWNER),
            )
        };
        let aside = WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0;
        style & WS_CAPTION.0 == WS_CAPTION.0
            && self.style() & aside == 0
            && owner.is_ok_and(|owner| owner.is_invalid())
    }

    /// Its app and itself, when it is an ordinary window beside the one in front: it comes to the
    /// front when it is opened. What lies under a dialog of its own app does not.
    pub fn beside(self) -> Option<Frontmost> {
        let front = Self::front()?;
        let (pid, of) = (self.pid(), front.pid());
        let apart = self != front && of != own() && (pid != of || front.is_ordinary());
        (apart && self.is_ordinary()).then(|| self.named())
    }

    fn named(self) -> Frontmost {
        let pid = self.pid();
        Frontmost {
            app: app_name(pid).unwrap_or_default(),
            bundle_id: app_id(pid),
            pid,
            window: Some(FrontWindow {
                id: self.0,
                title: self.title(),
            }),
        }
    }

    /// One of the system's own panels over everything, such as Start or Search. While it is open no
    /// other window comes to the front, whoever asks, and Escape closes it.
    pub fn is_panel(self) -> bool {
        self.class() == STORE_APP
    }

    pub fn is_system(self) -> bool {
        SYSTEM_CLASSES.contains(&self.class().as_str())
    }

    /// The topmost windows at a place that take a click there.
    pub fn at(point: Point) -> impl Iterator<Item = Self> {
        Self::all()
            .into_iter()
            .filter(move |window| window.rect().holds(point) && !window.is_glass())
    }
}

unsafe extern "system" fn collect(window: HWND, all: LPARAM) -> BOOL {
    // SAFETY: `all` is the vector of the call that enumerates, which outlives it.
    let all = unsafe { &mut *(all.0 as *mut Vec<HWND>) };
    all.push(window);
    true.into()
}

/// This program.
pub fn own() -> i64 {
    // SAFETY: it takes nothing and cannot fail.
    unsafe { GetCurrentProcessId() }.into()
}

/// The file a program was started from.
pub fn file(pid: i64) -> Option<String> {
    let mut path = [0; 1024];
    let mut length = path.len() as u32;
    // SAFETY: the handle is closed below, and the length is the buffer's.
    unsafe {
        let pid = u32::try_from(pid).ok()?;
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let into = PWSTR(path.as_mut_ptr());
        let read = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, into, &mut length);
        let _ = CloseHandle(process);
        read.ok()?;
    }
    Some(String::from_utf16_lossy(&path[..length as usize]))
}

/// A program's id, from its file.
pub fn id_of(file: &str) -> Option<String> {
    Some(Path::new(file).file_name()?.to_str()?.to_lowercase())
}

pub fn app_id(pid: i64) -> Option<String> {
    id_of(&file(pid)?)
}

/// What a program calls itself, as Task Manager shows it: its file's description, else its name.
pub fn app_name(pid: i64) -> Option<String> {
    name_of(&file(pid)?)
}

pub fn name_of(file: &str) -> Option<String> {
    description(file, FILE_VER_GET_LOCALISED)
        .or_else(|| Some(Path::new(file).file_stem()?.to_str()?.to_string()))
}

/// The same as the file itself has it, not in the user's language: English for what is Windows' own.
pub fn own_name_of(file: &str) -> Option<String> {
    description(file, FILE_VER_GET_NEUTRAL)
}

fn description(file: &str, language: GET_FILE_VERSION_INFO_FLAGS) -> Option<String> {
    let file = HSTRING::from(file);
    // SAFETY: the block has the size the system asked for, and what is found in it is read before
    // it goes.
    unsafe {
        let size = GetFileVersionInfoSizeExW(language, &file, &mut 0);
        let mut block = vec![0_u8; size as usize];
        let into = block.as_mut_ptr().cast();
        GetFileVersionInfoExW(language, &file, None, size, into).ok()?;
        let (mut found, mut length) = (std::ptr::null_mut(), 0);
        let read = |name: &HSTRING, found: *mut *mut _, length: *mut u32| {
            VerQueryValueW(block.as_ptr().cast(), name, found, length).as_bool()
        };
        let table = w!("\\VarFileInfo\\Translation").to_hstring();
        if !read(&table, &mut found, &mut length) || length < 4 {
            return None;
        }
        let [language, page] = *found.cast::<[u16; 2]>();
        let name = format!("\\StringFileInfo\\{language:04x}{page:04x}\\FileDescription");
        if !read(&name.into(), &mut found, &mut length) || length < 2 {
            return None;
        }
        // Its length counts the zero at its end.
        let text = std::slice::from_raw_parts(found.cast::<u16>(), length as usize - 1);
        let text = String::from_utf16_lossy(text);
        let text = text.trim_matches(['\0', ' ']);
        (!text.is_empty()).then(|| text.to_string())
    }
}

pub fn pointer() -> Point {
    let mut at = POINT::default();
    // SAFETY: it writes one point. It fails while another desktop has the input (the lock screen).
    let _ = unsafe { GetCursorPos(&mut at) };
    [at.x.into(), at.y.into()]
}

/// Whether a button of the mouse is down: a click that has begun is not over.
pub fn is_pressed() -> bool {
    // SAFETY: each reads one button's state.
    let down = |button: VIRTUAL_KEY| unsafe { GetAsyncKeyState(button.0.into()) } < 0;
    down(VK_LBUTTON) || down(VK_RBUTTON)
}

/// The longest time between the two presses of a double click, as the person has set it.
pub fn double_click() -> Duration {
    // SAFETY: it reads one number.
    Duration::from_millis(unsafe { GetDoubleClickTime() }.into())
}

/// The windows at a place as the landing rules look at them.
pub fn landings(point: Point) -> Vec<WindowAt> {
    Window::at(point)
        .map(|window| {
            let pid = window.pid();
            // Only one that covers its display may let clicks through.
            let may_let_through = window.may_let_through();
            WindowAt {
                pid,
                app_id: app_id(pid),
                may_let_through,
                covers_display: may_let_through,
                system: window.is_system(),
            }
        })
        .collect()
}

/// What a window is for a picture of those under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// It is not to be seen itself.
    KeptOut,
    Covers,
    /// It hides nothing in the picture: it is seen through, or no picture has it.
    Clear,
}

/// What shows of the windows that are kept out, of all windows from the front to the back.
pub fn showing(windows: impl IntoIterator<Item = (Rect, Part)>) -> Vec<Rect> {
    let mut over: Vec<Rect> = Vec::new();
    let mut shown = Vec::new();
    for (rect, part) in windows {
        match part {
            Part::KeptOut => shown.extend(uncovered(rect, &over)),
            Part::Covers => over.push(rect),
            Part::Clear => {}
        }
    }
    shown
}

pub struct Desktop;

impl Desk for Desktop {
    fn front(&self) -> Front {
        let Some(front) = Window::front() else {
            return Front::default();
        };
        let pid = front.pid();
        let above = Window::all().into_iter().take_while(|one| *one != front);
        // The program itself, or the host of a Store app.
        let of = [pid, front.process().into()];
        let above = above.filter(|one| of.contains(&one.process().into()));
        let mut above: Vec<u32> = above.map(|one| one.0).collect();
        above.reverse();
        Front {
            window: Some(front.named()),
            place: (!DESKTOP.contains(&front.class().as_str())).then(|| front.rect()),
            above,
        }
    }

    fn kept_out(&self, apps: &[String]) -> Vec<Rect> {
        if apps.is_empty() {
            return Vec::new();
        }
        let part = |window: &Window| {
            if app_id(window.pid()).is_some_and(|app| apps.contains(&app)) {
                Part::KeptOut
            } else if window.is_glass() || window.may_let_through() || window.is_left_out() {
                Part::Clear
            } else {
                Part::Covers
            }
        };
        let all = Window::all().into_iter();
        showing(all.map(|window| (window.rect(), part(&window))))
    }

    fn managers(&self, managers: &PasswordManagers) -> Vec<String> {
        let mut pids: Vec<i64> = Window::all().into_iter().map(Window::pid).collect();
        pids.sort_unstable();
        pids.dedup();
        let ids = pids.into_iter().filter_map(app_id);
        ids.filter(|id| managers.has_id(id)).collect()
    }

    fn displays(&self) -> Vec<Display> {
        displays::all()
    }

    fn pointer(&self) -> Point {
        pointer()
    }
}
