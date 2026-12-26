//! What tells whether the user speaks ([`ra_shell::live::detector`]) and what a press to talk does
//! ([`ra_shell::talk`]), for a shell that is not written in Rust.

use ra_embed::ffi::border;
use ra_shell::live::detector::Detector;
use ra_shell::talk::{By, Change, Mode, Presses};

/// What the header calls `ra_detector`.
pub struct RaDetector(Detector);

/// What the header calls `ra_presses`.
pub struct RaPresses(Presses);

#[unsafe(no_mangle)]
pub extern "C" fn ra_detector_new(cancels: bool) -> *mut RaDetector {
    border(
        |_| std::ptr::null_mut(),
        || Box::into_raw(Box::new(RaDetector(Detector::new(cancels)))),
    )
}

/// # Safety
/// As the header says for `ra_detector_process`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_detector_process(
    detector: *mut RaDetector,
    samples: *const i16,
    count: usize,
    played: f32,
    changes: *mut bool,
    room: usize,
) -> usize {
    border(
        |_| 0,
        || {
            if count == 0 {
                return 0;
            }
            // SAFETY: the caller's promise.
            let (detector, samples) =
                unsafe { (&mut *detector, std::slice::from_raw_parts(samples, count)) };
            let samples: Vec<f32> = samples
                .iter()
                .map(|one| f32::from(*one) / 32768.0)
                .collect();
            let made = detector.0.process(&samples, played);
            for (at, change) in made.iter().enumerate().take(room) {
                // SAFETY: the caller's promise, and `at` is less than `room`.
                unsafe { *changes.add(at) = *change };
            }
            made.len().min(room)
        },
    )
}

/// # Safety
/// As the header says for `ra_detector_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_detector_free(detector: *mut RaDetector) {
    // SAFETY: the caller's promise.
    border(drop, || drop(unsafe { Box::from_raw(detector) }));
}

fn by(number: u8) -> By {
    match number {
        0 => By::Key,
        1 => By::Bubble,
        2 => By::Figure,
        _ => By::Phone,
    }
}

fn said(change: Option<Change>) -> u8 {
    match change {
        None => 0,
        Some(Change::Begin) => 1,
        Some(Change::End) => 2,
        Some(Change::Mute) => 3,
        Some(Change::Unmute) => 4,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ra_presses_new(mode: u8) -> *mut RaPresses {
    let mode = match mode {
        0 => Mode::Hold,
        1 => Mode::Tap,
        _ => Mode::HoldOrTap,
    };
    border(
        |_| std::ptr::null_mut(),
        || Box::into_raw(Box::new(RaPresses(Presses::new(mode)))),
    )
}

/// # Safety
/// As the header says for `ra_presses_down`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_presses_down(
    presses: *mut RaPresses,
    source: u8,
    at_us: u64,
    live: u8,
) -> u8 {
    let live = match live {
        0 => None,
        muted => Some(muted == 2),
    };
    // SAFETY: the caller's promise.
    border(
        |_| 0,
        || said(unsafe { &mut *presses }.0.down(by(source), at_us, live)),
    )
}

/// # Safety
/// As the header says for `ra_presses_up`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_presses_up(presses: *mut RaPresses, source: u8, at_us: u64) -> u8 {
    // SAFETY: the caller's promise.
    border(
        |_| 0,
        || said(unsafe { &mut *presses }.0.up(by(source), at_us)),
    )
}

/// # Safety
/// As the header says for `ra_presses_ended`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_presses_ended(presses: *mut RaPresses) {
    // SAFETY: the caller's promise.
    border(drop, || unsafe { &mut *presses }.0.ended());
}

/// # Safety
/// As the header says for `ra_presses_holding`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_presses_holding(presses: *const RaPresses, at_us: u64) -> bool {
    // SAFETY: the caller's promise.
    border(|_| false, || unsafe { &*presses }.0.holding(at_us))
}

/// # Safety
/// As the header says for `ra_presses_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ra_presses_free(presses: *mut RaPresses) {
    // SAFETY: the caller's promise.
    border(drop, || drop(unsafe { Box::from_raw(presses) }));
}
