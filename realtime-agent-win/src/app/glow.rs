//! The small light by the pointer while the app is on and does no task: a window that no click
//! and no picture of the screen meets, moved on a thread of its own.

use std::sync::mpsc::channel;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC,
    CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, SelectObject,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{DefWindowProcW, HWND_TOPMOST};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, DispatchMessageW, GetMessageW, KillTimer, MSG, PostThreadMessageW,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE, SetTimer, SetWindowPos, ShowWindow, ULW_ALPHA,
    UpdateLayeredWindow, WM_QUIT, WM_TIMER, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use ra_desktop::glow::{FROM_TIP, SIDE, light};

use super::small;
use crate::desktop;

/// 60 times a second.
const EVERY_MS: u32 = 16;

pub struct Glow {
    thread: u32,
}

impl Glow {
    /// None where the system makes no such window: the app does without.
    pub fn show() -> Option<Self> {
        let (tell, told) = channel();
        std::thread::spawn(move || {
            // SAFETY: the window, its picture and the messages are this thread's own.
            unsafe {
                let Some(window) = window() else {
                    let _ = tell.send(None);
                    return;
                };
                let timer = SetTimer(Some(window), 1, EVERY_MS, None);
                // Its queue is there since the window is.
                let _ = tell.send(Some(GetCurrentThreadId()));
                let mut message = MSG::default();
                let mut last = None;
                while GetMessageW(&mut message, None, 0, 0).as_bool() {
                    if message.message == WM_TIMER {
                        let at = desktop::pointer();
                        if last.replace(at) != Some(at) {
                            follow(window, at.map(|side| side as i32));
                        }
                    }
                    DispatchMessageW(&message);
                }
                let _ = KillTimer(Some(window), timer);
                let _ = DestroyWindow(window);
            }
        });
        let thread = told.recv().ok().flatten()?;
        Some(Self { thread })
    }
}

impl Drop for Glow {
    fn drop(&mut self) {
        // SAFETY: the thread has a queue since it said its number.
        let _ = unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
    }
}

unsafe extern "system" fn plain(window: HWND, what: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: these are the arguments the system called with.
    unsafe { DefWindowProcW(window, what, w, l) }
}

unsafe fn window() -> Option<HWND> {
    // SAFETY: each object made here is freed here, but for the window, which has its picture.
    unsafe {
        let over =
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let window = small::window("ra-glow", plain, over, WS_POPUP, None)?;
        small::leave_out(window);
        let about = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SIDE,
                // From the top row down.
                biHeight: -SIDE,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let context = CreateCompatibleDC(None);
        let mut pixels = std::ptr::null_mut();
        let picture = CreateDIBSection(None, &about, DIB_RGB_COLORS, &mut pixels, None, 0).ok()?;
        let light = light();
        std::ptr::copy_nonoverlapping(light.as_ptr(), pixels.cast(), light.len());
        let before = SelectObject(context, picture.into());
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
            ..Default::default()
        };
        let size = SIZE { cx: SIDE, cy: SIDE };
        let from = POINT::default();
        let shown = UpdateLayeredWindow(
            window,
            None,
            None,
            Some(&size),
            Some(context),
            Some(&from),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
        SelectObject(context, before);
        let _ = DeleteObject(picture.into());
        let _ = DeleteDC(context);
        shown.ok()?;
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        Some(window)
    }
}

fn follow(window: HWND, [x, y]: [i32; 2]) {
    let [x, y] = [x + FROM_TIP[0] - SIDE / 2, y + FROM_TIP[1] - SIDE / 2];
    let how = SWP_NOSIZE | SWP_NOACTIVATE;
    // SAFETY: the window is this thread's own. It is put on top anew: another program's window
    // may have come over it.
    let _ = unsafe { SetWindowPos(window, Some(HWND_TOPMOST), x, y, 0, 0, how) };
}
