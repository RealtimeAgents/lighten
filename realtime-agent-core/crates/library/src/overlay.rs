//! When and where the small windows are ([`ra_shell::overlay`]), for a shell in another language: what
//! happens and how they stand as JSON, the pointer in numbers. The forms are in `ra_embed.h`.

use std::ffi::c_char;
use std::sync::{Mutex, MutexGuard, PoisonError};

use ra_embed::ffi::{border, bytes, c_string};
use ra_shell::overlay::{Overlay, Pointed};
use serde::Deserialize;
use serde_json::json;

/// What the header calls `ra_overlay`. The input of the user's is watched on another thread than the windows
/// are on.
pub struct RaOverlay(Mutex<Overlay>);

impl RaOverlay {
    fn there(&self) -> MutexGuard<'_, Overlay> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Text {
    id: String,
    text: String,
    append: bool,
}

/// # Safety
/// As the header says for `ra_overlay_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_overlay_new(setup: *const u8, len: usize) -> *mut RaOverlay {
    border(
        |_| std::ptr::null_mut(),
        || {
            // SAFETY: the caller's promise.
            let setup = serde_json::from_slice(unsafe { bytes(setup, len) });
            let overlay = Overlay::new(&setup.expect("the shell's setup reads"));
            Box::into_raw(Box::new(RaOverlay(Mutex::new(overlay))))
        },
    )
}

/// # Safety
/// As the header says for `ra_overlay_tell`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_overlay_tell(
    overlay: *const RaOverlay,
    happens: *const u8,
    len: usize,
    now_us: u64,
) -> *mut c_char {
    border(
        |_| std::ptr::null_mut(),
        || {
            // SAFETY: the caller's promise.
            let (overlay, happens) = unsafe { (&*overlay, bytes(happens, len)) };
            let stands = match happens {
                [] => overlay.there().stands(now_us),
                happens => {
                    let happens = serde_json::from_slice(happens);
                    let happens = happens.expect("what the shell tells reads");
                    overlay.there().tell(happens, now_us)
                }
            };
            c_string(&json!(stands).to_string())
        },
    )
}

/// # Safety
/// As the header says for `ra_overlay_pointer`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_overlay_pointer(
    overlay: *const RaOverlay,
    x: f64,
    y: f64,
    pressed: bool,
    told: *mut f64,
) -> u8 {
    border(
        |_| 0,
        || {
            // SAFETY: the caller's promise.
            let pointed = unsafe { &*overlay }.there().pointer([x, y], pressed);
            let Pointed {
                takes_clicks,
                told: page,
                moved,
                dropped,
            } = pointed;
            if let Some((at, _)) = page {
                // SAFETY: the caller's promise: there is room for two.
                unsafe { told.cast::<[f64; 2]>().write(at) };
            }
            let is_on = page.is_some_and(|(_, is_on)| is_on);
            [takes_clicks, page.is_some(), is_on, moved, dropped]
                .into_iter()
                .rev()
                .fold(0, |all, one| all << 1 | u8::from(one))
        },
    )
}

/// # Safety
/// As the header says for `ra_overlay_press`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_overlay_press(
    overlay: *const RaOverlay,
    x: f64,
    y: f64,
    now_us: u64,
) -> bool {
    // SAFETY: the caller's promise.
    border(
        |_| true,
        || unsafe { &*overlay }.there().press([x, y], now_us),
    )
}

/// # Safety
/// As the header says for `ra_overlay_takes`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_overlay_takes(overlay: *const RaOverlay, x: f64, y: f64) -> bool {
    // SAFETY: the caller's promise.
    border(|_| false, || unsafe { &*overlay }.there().takes([x, y]))
}

/// # Safety
/// As the header says for `ra_overlay_line`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_overlay_line(
    overlay: *const RaOverlay,
    text: *const u8,
    len: usize,
) -> *mut c_char {
    border(
        |_| std::ptr::null_mut(),
        || {
            // SAFETY: the caller's promise.
            let (overlay, text) = unsafe { (&*overlay, bytes(text, len)) };
            let Text { id, text, append } = serde_json::from_slice(text).expect("the text reads");
            let line = overlay.there().line(&id, &text, append);
            line.map_or(std::ptr::null_mut(), |line| c_string(&line))
        },
    )
}

/// # Safety
/// As the header says for `ra_overlay_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_overlay_free(overlay: *mut RaOverlay) {
    border(drop, || {
        if !overlay.is_null() {
            // SAFETY: the caller's promise: it came from `ra_overlay_new` and is not used again.
            drop(unsafe { Box::from_raw(overlay) });
        }
    });
}
