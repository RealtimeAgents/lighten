//! The small windows on the card that are the system's own: its two buttons, which take clicks while
//! the card lets them through, and the task's text field, where every input method works as it does
//! in other programs.

use std::cell::RefCell;

use ra_desktop::system::{Did, SmallWindows};
use ra_protocol::Rect;
use ra_shell::overlay::Buttons;
use ra_words::say;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CLIP_DEFAULT_PRECIS, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET, DeleteObject,
    EndPaint, FillRect, HBRUSH, HDC, HFONT, InvalidateRect, OUT_DEFAULT_PRECIS, PAINTSTRUCT,
    PROOF_QUALITY, SetBkColor, SetTextColor,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{EM_SETCUEBANNER, EM_SETMARGINS};
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, EC_LEFTMARGIN, EC_RIGHTMARGIN, ES_AUTOHSCROLL, GetClientRect,
    GetWindowTextLengthW, GetWindowTextW, HWND_TOPMOST, IDC_HAND, LWA_ALPHA, LoadCursorW,
    MA_NOACTIVATE, MoveWindow, RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, SendMessageW, SetCursor, SetLayeredWindowAttributes, SetWindowDisplayAffinity,
    SetWindowPos, SetWindowTextW, ShowWindow, WA_INACTIVE, WDA_EXCLUDEFROMCAPTURE, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_ACTIVATE, WM_CHAR, WM_CTLCOLOREDIT, WM_KEYDOWN, WM_LBUTTONUP,
    WM_MOUSEACTIVATE, WM_PAINT, WM_SETCURSOR, WM_SETFONT, WNDCLASSW, WNDPROC, WS_CHILD,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::desktop::Window;
use crate::open;

/// Red, green and blue as the system writes a colour.
const fn colour(r: u32, g: u32, b: u32) -> COLORREF {
    COLORREF(r | g << 8 | b << 16)
}

const FIELD: COLORREF = colour(255, 255, 255);
const INK: COLORREF = colour(28, 28, 30);
const WHITE: COLORREF = colour(255, 255, 255);

type Tell = Box<dyn Fn(Did)>;

thread_local! {
    /// The windows are on the app's one thread with windows, and so is what they tell.
    static TELL: RefCell<Option<Tell>> = const { RefCell::new(None) };
    static LOOK: RefCell<Look> = RefCell::new(Look::default());
}

/// What the text is drawn with, which a display's scale changes.
#[derive(Default)]
struct Look {
    font: HFONT,
    field: HBRUSH,
}

fn tell(did: Did) {
    TELL.with_borrow(|tell| {
        if let Some(tell) = tell {
            tell(did);
        }
    });
}

/// A window of a class of its own, hidden.
pub fn window(
    class: &str,
    hears: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    over: WINDOW_EX_STYLE,
    style: WINDOW_STYLE,
    name: Option<PCWSTR>,
) -> Option<HWND> {
    let class = HSTRING::from(class);
    let hears: WNDPROC = Some(hears);
    // SAFETY: the class is made once, and stays as long as the program: asked for again it is
    // refused, and there.
    unsafe {
        let module = GetModuleHandleW(None).ok()?;
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: hears,
            hInstance: module.into(),
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        });
        let name = name.unwrap_or(w!("Lighten"));
        let module = Some(module.into());
        CreateWindowExW(
            over, &class, name, style, 0, 0, 1, 1, None, None, module, None,
        )
        .ok()
    }
}

/// Leaves a window of the app's out of every picture of the screen, the agent's own among them.
pub fn leave_out(window: HWND) {
    // SAFETY: it changes this program's own window. Before Windows 10's version 2004 it is
    // refused, and the pictures show the window.
    let _ = unsafe { SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE) };
}

pub struct Small {
    stop: HWND,
    /// Over the arrow that the page draws, and as good as clear: it is there for the clicks.
    arrow: HWND,
    field: HWND,
    edit: HWND,
    scale: f64,
    open: bool,
}

impl Small {
    /// What the empty field says: that a task goes in it, or the answer to what the agent asked.
    fn invites(&self, answers: bool) {
        let words = match answers {
            true => say!("field.answer"),
            false => say!("field.empty"),
        };
        let words = HSTRING::from(words.shown());
        // SAFETY: the windows are this thread's own, and the text is copied.
        unsafe {
            // It stays while the field is empty, also once the field has the keyboard.
            SendMessageW(
                self.edit,
                EM_SETCUEBANNER,
                Some(WPARAM(1)),
                Some(LPARAM(words.as_ptr() as isize)),
            );
        }
    }

    fn at_scale(&mut self, scale: f64) {
        if self.scale == scale {
            return;
        }
        self.scale = scale;
        // SAFETY: the old font is freed once nothing draws with it.
        unsafe {
            let font = CreateFontW(
                -(14.0 * scale).round() as i32,
                0,
                0,
                0,
                500,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                PROOF_QUALITY,
                0,
                w!("Segoe UI"),
            );
            let old = LOOK.with_borrow_mut(|look| {
                if look.field.is_invalid() {
                    look.field = CreateSolidBrush(FIELD);
                }
                std::mem::replace(&mut look.font, font)
            });
            let set = Some(WPARAM(font.0 as usize));
            SendMessageW(self.edit, WM_SETFONT, set, Some(LPARAM(1)));
            let _ = DeleteObject(old.into());
            let margin = (4.0 * scale).round() as isize;
            let sides = Some(WPARAM((EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize));
            let margins = Some(LPARAM(margin | margin << 16));
            SendMessageW(self.edit, EM_SETMARGINS, sides, margins);
        }
    }

    /// The field's place, and the text's in it.
    fn over(&self, place: &Rect, scale: f64) {
        let [x, y, w, h] = whole(place);
        let line = (20.0 * scale).round() as i32;
        let side = (12.0 * scale).round() as i32;
        // SAFETY: the windows are this thread's own.
        unsafe {
            let _ = SetWindowPos(self.field, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
            let _ = MoveWindow(self.edit, side, (h - line) / 2, w - 2 * side, line, true);
        }
    }
}

impl SmallWindows for Small {
    fn new(told: impl Fn(Did) + 'static) -> Option<Self> {
        TELL.set(Some(Box::new(told)));
        let over = WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
        let stop = window(
            "ra-stop",
            stop_hears,
            over | WS_EX_NOACTIVATE,
            WS_POPUP,
            Some(w!("Stop Lighten")),
        )?;
        let arrow = window(
            "ra-arrow",
            arrow_hears,
            over | WS_EX_NOACTIVATE | WS_EX_LAYERED,
            WS_POPUP,
            Some(w!("Show or hide the steps")),
        )?;
        // SAFETY: the window is this thread's own. One that is quite clear gets no clicks.
        unsafe { SetLayeredWindowAttributes(arrow, COLORREF(0), 1, LWA_ALPHA).ok()? };
        let field = window("ra-field", field_hears, over, WS_POPUP, None)?;
        let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL as u32);
        // SAFETY: both windows are this thread's own, and the texts are constants.
        let edit = unsafe {
            let round = DWMWCP_ROUND;
            for window in [stop, arrow, field] {
                leave_out(window);
                // Before Windows 11 the corners stay square.
                let _ = DwmSetWindowAttribute(
                    window,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    (&raw const round).cast(),
                    size_of_val(&round) as u32,
                );
            }
            let edit = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("EDIT"),
                w!(""),
                style,
                0,
                0,
                1,
                1,
                Some(field),
                None,
                None,
                None,
            )
            .ok()?;
            if !SetWindowSubclass(edit, Some(edit_hears), 1, 0).as_bool() {
                return None;
            }
            edit
        };
        let made = Self {
            stop,
            arrow,
            field,
            edit,
            scale: 0.0,
            open: false,
        };
        made.speaks();
        Some(made)
    }

    fn speaks(&self) {
        self.invites(false);
        // SAFETY: the window is this thread's own.
        unsafe {
            let _ = InvalidateRect(Some(self.stop), None, true);
        }
    }

    fn buttons(&mut self, at: &Buttons, scale: f64) {
        self.at_scale(scale);
        for (window, place) in [(self.stop, &at.stop), (self.arrow, &at.arrow)] {
            // SAFETY: the window is this thread's own.
            unsafe {
                match place {
                    Some(place) => {
                        let how = SWP_NOACTIVATE | SWP_SHOWWINDOW;
                        let [x, y, w, h] = whole(place);
                        let _ = SetWindowPos(window, Some(HWND_TOPMOST), x, y, w, h, how);
                        let _ = InvalidateRect(Some(window), None, true);
                    }
                    None => {
                        let _ = ShowWindow(window, SW_HIDE);
                    }
                }
            }
        }
    }

    fn is_open(&self) -> bool {
        self.open
    }

    fn open(&mut self, place: &Rect, scale: f64, answers: bool) {
        self.at_scale(scale);
        self.over(place, scale);
        if self.open {
            return;
        }
        self.open = true;
        self.invites(answers);
        // SAFETY: the windows are this thread's own.
        unsafe {
            let _ = SetWindowTextW(self.edit, w!(""));
            let _ = ShowWindow(self.field, SW_SHOWNOACTIVATE);
            open::raise(Window(self.field.0 as usize as u32));
            let _ = SetFocus(Some(self.edit));
        }
    }

    fn close(&mut self) {
        // First: hidden, it loses the keyboard, which would close it once more.
        self.open = false;
        // SAFETY: the window is this thread's own.
        let _ = unsafe { ShowWindow(self.field, SW_HIDE) };
    }
}

fn whole(rect: &Rect) -> [i32; 4] {
    [rect.x, rect.y, rect.w, rect.h].map(|length| length.round() as i32)
}

/// What a button does with what every button hears: a click on it is `did`.
fn button_hears(what: u32, did: Did) -> Option<LRESULT> {
    match what {
        WM_LBUTTONUP => tell(did),
        // The program that is in front stays there.
        WM_MOUSEACTIVATE => return Some(LRESULT(MA_NOACTIVATE as isize)),
        WM_SETCURSOR => {
            // SAFETY: the hand is the system's own.
            unsafe { SetCursor(LoadCursorW(None, IDC_HAND).ok()) };
            return Some(LRESULT(1));
        }
        _ => {}
    }
    None
}

unsafe extern "system" fn arrow_hears(window: HWND, what: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    button_hears(what, Did::Arrow).unwrap_or_else(|| {
        // SAFETY: these are the arguments the system called with.
        unsafe { DefWindowProcW(window, what, w, l) }
    })
}

unsafe extern "system" fn stop_hears(window: HWND, what: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if let Some(done) = button_hears(what, Did::Stop) {
        return done;
    }
    match what {
        WM_PAINT => {
            // SAFETY: the painting ends as it began, and what is made for it is freed.
            unsafe {
                let mut paint = PAINTSTRUCT::default();
                let canvas = BeginPaint(window, &mut paint);
                let mut all = RECT::default();
                let _ = GetClientRect(window, &mut all);
                // White with a dark square a third as wide in it, as the Mac's.
                let side = all.right / 3;
                let [x, y] = [(all.right - side) / 2, (all.bottom - side) / 2];
                let square = RECT {
                    left: x,
                    top: y,
                    right: x + side,
                    bottom: y + side,
                };
                for (part, colour) in [(all, WHITE), (square, INK)] {
                    let brush = CreateSolidBrush(colour);
                    FillRect(canvas, &part, brush);
                    let _ = DeleteObject(brush.into());
                }
                let _ = EndPaint(window, &paint);
            }
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: these are the arguments the system called with.
    unsafe { DefWindowProcW(window, what, w, l) }
}

unsafe extern "system" fn field_hears(window: HWND, what: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match what {
        // A click elsewhere closes it.
        WM_ACTIVATE if w.0 as u32 & 0xFFFF == WA_INACTIVE => tell(Did::Typed(None)),
        WM_CTLCOLOREDIT => {
            let canvas = HDC(w.0 as *mut _);
            // SAFETY: the canvas is the one the system draws the text on now.
            unsafe {
                SetTextColor(canvas, INK);
                SetBkColor(canvas, FIELD);
            }
            return LRESULT(LOOK.with_borrow(|look| look.field.0 as isize));
        }
        WM_PAINT => {
            // SAFETY: the painting ends as it began.
            unsafe {
                let mut paint = PAINTSTRUCT::default();
                let canvas = BeginPaint(window, &mut paint);
                let ground = LOOK.with_borrow(|look| look.field);
                FillRect(canvas, &paint.rcPaint, ground);
                let _ = EndPaint(window, &paint);
            }
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: these are the arguments the system called with.
    unsafe { DefWindowProcW(window, what, w, l) }
}

unsafe extern "system" fn edit_hears(
    window: HWND,
    what: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    let key = |key: u16| w.0 == usize::from(key);
    match what {
        // An input method takes the key of its own before it comes here.
        WM_KEYDOWN if key(VK_RETURN.0) => {
            let text = written(window);
            let text = text.trim();
            tell(Did::Typed((!text.is_empty()).then(|| text.to_string())));
            return LRESULT(0);
        }
        WM_KEYDOWN if key(VK_ESCAPE.0) => {
            tell(Did::Typed(None));
            return LRESULT(0);
        }
        // The two would make the system's sound for a key that writes nothing.
        WM_CHAR if key(VK_RETURN.0) || key(VK_ESCAPE.0) => return LRESULT(0),
        _ => {}
    }
    // SAFETY: these are the arguments the system called with.
    unsafe { DefSubclassProc(window, what, w, l) }
}

fn written(edit: HWND) -> String {
    // SAFETY: the buffer has room for the text and the zero after it.
    unsafe {
        let mut text = vec![0; GetWindowTextLengthW(edit) as usize + 1];
        let length = GetWindowTextW(edit, &mut text);
        String::from_utf16_lossy(&text[..length as usize])
    }
}
