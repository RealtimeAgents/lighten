//! The app, as it is installed: no terminal belongs to it.
#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    ra_desktop::run::<ra_win::here::Windows>(&arguments)
}

#[cfg(not(windows))]
fn main() {
    eprintln!("This program is for Windows.");
}
