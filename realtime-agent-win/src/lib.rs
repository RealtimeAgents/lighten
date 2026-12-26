//! The Windows app: what the parts of `ra-shell` need of the system, one module per subject. All
//! places are physical pixels of the desktop that all displays share; the program says it is aware
//! of each display's scale before it asks for the first one ([`displays::aware`]).

#![cfg(windows)]
// The system's own constants are written in its way, also where a pattern names one.
#![allow(non_upper_case_globals)]

pub mod access;
pub mod app;
pub mod apps;
pub mod capture;
pub mod desktop;
pub mod displays;
pub mod here;
pub mod hooks;
pub mod input;
pub mod keyboard;
pub mod open;
pub mod secrets;
pub mod self_test;
pub mod settings;
pub mod text;

/// The version that scripts/package.sh builds; the workspace's in any other build.
pub const VERSION: &str = match option_env!("RA_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};
