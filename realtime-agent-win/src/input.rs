//! The mouse and the keyboard as this program posts them (`SendInput`), each event marked as its
//! own so that the person's are told from them ([`crate::hooks`]).

use std::time::{Duration, Instant};

use ra_protocol::{Button, Point};
use ra_shell::plan::{Key, Step};
use ra_shell::poster::EventSink;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL,
    TOKEN_QUERY, TokenIntegrityLevel,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSE_EVENT_FLAGS,
    MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput,
    VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE, VK_LWIN, VK_MENU, VK_RWIN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DLGC_HASSETSEL, DLGC_WANTCHARS, GUITHREADINFO, GetGUIThreadInfo, GetSystemMetrics,
    PostMessageW, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_SWAPBUTTON, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN, SMTO_ABORTIFHUNG, SendMessageTimeoutW, UNICODE_NOCHAR, WHEEL_DELTA, WM_CHAR,
    WM_GETDLGCODE, WM_KEYDOWN, WM_KEYUP, WM_UNICHAR,
};

use crate::desktop::{self, Window};
use crate::keyboard;

/// What marks this program's own events.
pub const OWN: usize = 0x5241_5749;

/// The desktop that all displays share, in pixels: its corner and its size.
fn desk() -> ([i32; 2], [i32; 2]) {
    // SAFETY: each reads one number.
    unsafe {
        (
            [SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN].map(|which| GetSystemMetrics(which)),
            [SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN].map(|which| GetSystemMetrics(which)),
        )
    }
}

/// A place along a side of the desktop as the system takes it, in 65536ths of that side: the
/// smallest number it reads as this very pixel.
pub fn along(at: f64, from: i32, side: i32) -> i32 {
    let pixel = (at.floor() as i64 - i64::from(from)).clamp(0, i64::from(side.max(1)) - 1);
    ((pixel * 65536 + i64::from(side.max(1)) - 1) / i64::from(side.max(1))) as i32
}

fn mouse(flags: MOUSE_EVENT_FLAGS, at: Option<Point>, wheel: i32) -> INPUT {
    let (corner, size) = desk();
    let (to, place) = match at {
        Some(at) => (
            [0, 1].map(|axis| along(at[axis], corner[axis], size[axis])),
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
        ),
        None => ([0, 0], MOUSE_EVENT_FLAGS(0)),
    };
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: to[0],
                dy: to[1],
                mouseData: wheel as u32,
                dwFlags: flags | place,
                time: 0,
                dwExtraInfo: OWN,
            },
        },
    }
}

fn stroke(code: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(code),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: OWN,
            },
        },
    }
}

fn key(key: &Key, up: bool) -> INPUT {
    let (scan, extended) = keyboard::place(key.code);
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    stroke(key.code, scan, flags)
}

/// The mouse's buttons may be swapped for a left hand: what is posted is a button of the mouse,
/// and what is meant is the click it makes.
fn button(which: Button, down: bool) -> MOUSE_EVENT_FLAGS {
    // SAFETY: it reads one number.
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    match (which, swapped, down) {
        (Button::Left, false, true) | (Button::Right, true, true) => MOUSEEVENTF_LEFTDOWN,
        (Button::Left, false, false) | (Button::Right, true, false) => MOUSEEVENTF_LEFTUP,
        (Button::Right, false, true) | (Button::Left, true, true) => MOUSEEVENTF_RIGHTDOWN,
        (Button::Right, false, false) | (Button::Left, true, false) => MOUSEEVENTF_RIGHTUP,
        (Button::Middle, _, true) => MOUSEEVENTF_MIDDLEDOWN,
        (Button::Middle, _, false) => MOUSEEVENTF_MIDDLEUP,
    }
}

/// The events of one step. A wait has none.
pub fn events(step: &Step) -> Vec<INPUT> {
    let still = MOUSE_EVENT_FLAGS(0);
    match step {
        Step::Move(at) | Step::Drag(at, _) => vec![mouse(still, Some(*at), 0)],
        Step::ButtonDown {
            button: which, at, ..
        } => {
            vec![mouse(button(*which, true), Some(*at), 0)]
        }
        Step::ButtonUp {
            button: which, at, ..
        } => {
            vec![mouse(button(*which, false), Some(*at), 0)]
        }
        Step::Scroll { at, dx, dy } => {
            let turn = WHEEL_DELTA as i32;
            let mut all = vec![mouse(still, Some(*at), 0)];
            // The system's wheel turns up for a positive number, the core's down.
            if *dy != 0 {
                all.push(mouse(MOUSEEVENTF_WHEEL, None, -dy * turn));
            }
            if *dx != 0 {
                all.push(mouse(MOUSEEVENTF_HWHEEL, None, dx * turn));
            }
            all
        }
        Step::KeyDown(one) => vec![key(one, false)],
        Step::KeyUp(one) => vec![key(one, true)],
        Step::SystemKey(one) => vec![key(one, false), key(one, true)],
        Step::Text(text) => text
            .encode_utf16()
            .flat_map(|unit| {
                [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP]
                    .map(|flags| stroke(0, unit, flags))
            })
            .collect(),
        Step::Wait { .. } => Vec::new(),
    }
}

fn send(events: &[INPUT]) -> Result<(), String> {
    // SAFETY: each event is whole, and the size is one event's.
    let sent = unsafe { SendInput(events, size_of::<INPUT>() as i32) };
    match sent as usize == events.len() {
        true => Ok(()),
        false => Err(format!(
            "Windows took no input: {}. It takes none while it is locked, or while it asks for an \
             administrator's word",
            windows::core::Error::from_thread().message()
        )),
    }
}

/// A key that no keyboard has goes up: nothing hears of it, but it makes this program the one that
/// had the last input, and only that one may bring a window to the front.
pub fn take_the_floor() {
    const NO_KEY: u16 = 0xE8;
    let _ = send(&[stroke(NO_KEY, 0, KEYEVENTF_KEYUP)]);
}

pub fn press_escape() {
    let (code, scan) = (VK_ESCAPE.0, 1);
    let up = stroke(code, scan, KEYEVENTF_KEYUP);
    let _ = send(&[stroke(code, scan, KEYBD_EVENT_FLAGS(0)), up]);
}

/// How much a program may do, as the system ranks it; `None` when it does not say.
fn rank(process: HANDLE) -> Option<u32> {
    let mut token = HANDLE::default();
    // Room for the label and the one identifier it points to.
    let mut label = [0_u64; 16];
    // SAFETY: the token is closed below; the identifier is in the buffer it was written with.
    unsafe {
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let into = label.as_mut_ptr().cast();
        let size = size_of_val(&label) as u32;
        let read = GetTokenInformation(token, TokenIntegrityLevel, Some(into), size, &mut 0);
        let _ = CloseHandle(token);
        read.ok()?;
        let sid = (*label.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        let last = u32::from(*GetSidSubAuthorityCount(sid)) - 1;
        Some(*GetSidSubAuthority(sid, last))
    }
}

/// Whether a window's program runs with more rights than this one. The system then drops what is
/// posted to it, and says nothing.
pub fn outranks(window: Window) -> bool {
    let Ok(pid) = u32::try_from(window.pid()) else {
        return false;
    };
    // SAFETY: the handle is closed; this process's own needs no closing.
    unsafe {
        let own = rank(GetCurrentProcess());
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let theirs = rank(process);
        let _ = CloseHandle(process);
        match (own, theirs) {
            (Some(own), Some(theirs)) => theirs > own,
            // An administrator's program does not even say.
            (_, None) => true,
            (None, _) => false,
        }
    }
}

pub const ADMINISTRATOR: &str = "that window's program runs with administrator rights, and \
     Windows lets no other program click or type there; the user has to do it, or start Lighten \
     as administrator";

/// How a control takes a character that is handed to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Takes {
    /// As `WM_UNICHAR`: it says so when it is asked with `UNICODE_NOCHAR`, as rich text fields do.
    Whole,
    /// As `WM_CHAR`, one for each half of a rare one: a text field that wants characters.
    Halves,
}

/// The control that has the keyboard, where it is a text field that takes characters without keys.
///
/// Those that come as keys go through the system's text service, beside the program, and an input
/// method looks at each. Of a burst it may find only the last one: Notepad on Windows 11 then
/// writes that one again and again, and a dialog that saves a file loses most of a path. A pause between two
/// does not cure it.
fn field_in_front() -> Option<HWND> {
    // With one of these down a character is a command.
    let held = [VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN];
    let mut about = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: each reads the state of one key, or writes a structure that says its size.
    unsafe {
        if held.iter().any(|key| GetAsyncKeyState(key.0.into()) < 0) {
            return None;
        }
        GetGUIThreadInfo(0, &mut about).ok()?;
    }
    Some(about.hwndFocus)
}

fn takes(control: HWND) -> Option<Takes> {
    if answer(control, WM_UNICHAR, UNICODE_NOCHAR as usize) == 1 {
        return Some(Takes::Whole);
    }
    let field = (DLGC_WANTCHARS | DLGC_HASSETSEL) as usize;
    let is_field = answer(control, WM_GETDLGCODE, 0) & field == field;
    is_field.then_some(Takes::Halves)
}

/// Nothing from a control that is gone or hangs.
fn answer(control: HWND, asked: u32, with: usize) -> usize {
    const WAIT_MS: u32 = 100;
    let mut answer = 0;
    let (with, none) = (WPARAM(with), LPARAM(0));
    // SAFETY: the messages carry numbers alone, and the answer is one.
    unsafe {
        let how = SMTO_ABORTIFHUNG;
        SendMessageTimeoutW(control, asked, with, none, how, WAIT_MS, Some(&mut answer));
    }
    answer
}

/// A real key takes this long through the text service: what is handed over sooner comes before it.
const KEY_COMES: Duration = Duration::from_millis(60);
/// A line end this soon after characters that were handed over is part of the same text.
const GOES_ON: Duration = Duration::from_millis(200);

fn hand(control: HWND, what: u32, value: u32, about: u32) -> Result<(), String> {
    // SAFETY: the message carries numbers alone.
    unsafe {
        PostMessageW(
            Some(control),
            what,
            WPARAM(value as usize),
            LPARAM(about as i32 as isize),
        )
    }
    .map_err(|error| format!("Windows did not hand the text over: {}", error.message()))
}

/// Hands a line of text to a control that takes it without keys; false for any other.
pub fn hand_text(control: HWND, text: &str) -> Result<bool, String> {
    match takes(control) {
        Some(Takes::Whole) => text
            .chars()
            .try_for_each(|one| hand(control, WM_UNICHAR, one.into(), 1))?,
        Some(Takes::Halves) => text
            .encode_utf16()
            .try_for_each(|half| hand(control, WM_CHAR, half.into(), 1))?,
        None => return Ok(false),
    }
    Ok(true)
}

/// The real mouse and keyboard.
#[derive(Default)]
pub struct Mouse {
    /// The window last asked about, and the answer: a text is many events.
    asked: Option<(Window, bool)>,
    /// The control that characters were handed to last, and when.
    given: Option<(isize, Instant)>,
    /// When a key was last posted as a key.
    key: Option<Instant>,
}

impl Mouse {
    /// Text for a control that takes it so; false for any other, which gets keys.
    fn gives(&mut self, step: &Step) -> Result<bool, String> {
        match step {
            Step::Text(text) => {
                let field = field_in_front().filter(|field| takes(*field).is_some());
                let Some(control) = field else {
                    return Ok(false);
                };
                if let Some(key) = self.key {
                    std::thread::sleep(KEY_COMES.saturating_sub(key.elapsed()));
                }
                hand_text(control, text)?;
                self.key = None;
                self.given = Some((control.0 as isize, Instant::now()));
                Ok(true)
            }
            // The line ends and tabs of a text go the same way, or they would come after it.
            Step::KeyDown(key) | Step::KeyUp(key)
                if ["enter", "tab"].contains(&key.name.as_str()) =>
            {
                let given = self.given.filter(|(_, at)| at.elapsed() < GOES_ON);
                let Some((control, _)) = given else {
                    return Ok(false);
                };
                let about = 1 | u32::from(keyboard::place(key.code).0) << 16;
                let (what, about) = match step {
                    Step::KeyDown(_) => (WM_KEYDOWN, about),
                    _ => (WM_KEYUP, about | 0xC000_0000),
                };
                hand(HWND(control as *mut _), what, key.code.into(), about)?;
                self.given = Some((control, Instant::now()));
                Ok(true)
            }
            _ => {
                self.given = None;
                Ok(false)
            }
        }
    }

    fn is_out_of_reach(&mut self, window: Window) -> bool {
        match self.asked {
            Some((last, answer)) if last == window => answer,
            _ => self.asked.insert((window, outranks(window))).1,
        }
    }
}

impl EventSink for Mouse {
    fn pointer(&self) -> Point {
        desktop::pointer()
    }

    fn post(&mut self, step: &Step) -> Result<(), String> {
        let gets_it = match step {
            Step::ButtonDown { at, .. } | Step::Scroll { at, .. } => Window::at(*at).next(),
            Step::KeyDown(_) | Step::Text(_) => Window::front(),
            _ => None,
        };
        if gets_it.is_some_and(|window| self.is_out_of_reach(window)) {
            return Err(ADMINISTRATOR.into());
        }
        if self.gives(step)? {
            return Ok(());
        }
        if matches!(step, Step::KeyDown(_) | Step::KeyUp(_) | Step::SystemKey(_)) {
            self.key = Some(Instant::now());
        }
        send(&events(step))
    }
}
