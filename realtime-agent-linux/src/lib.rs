//! The Linux app: what the parts of `ra-shell` need of the system, one module per subject. All
//! places are pixels of the screen that all displays share, as X11 has them.
//!
//! What is X11's own is in [`x11`]: the picture, the windows, the mouse and keyboard, and the
//! person's own input. A desktop on Wayland gives these in other ways
//! (docs/install/linux.md, "Wayland"): they would be a module beside it, and [`settings::machine`]
//! the place that picks one.

#![cfg(target_os = "linux")]

pub mod access;
#[cfg(feature = "app")]
pub mod app;
pub mod here;
pub mod open;
pub mod secrets;
pub mod self_test;
pub mod settings;
pub mod x11;

/// The version that scripts/package.sh builds; the workspace's in any other build.
pub const VERSION: &str = match option_env!("RA_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};
