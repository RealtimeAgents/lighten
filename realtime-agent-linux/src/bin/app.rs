//! The app, as it is installed.

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    use ra_linux::here::Linux;
    use ra_linux::x11::let_go;
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.iter().any(|one| one == let_go::FLAG) {
        return let_go::run();
    }
    // The toolkit would take Wayland where it finds it, whose windows cannot be put anywhere.
    // SAFETY: no other thread runs yet.
    unsafe { std::env::set_var("GDK_BACKEND", "x11") };
    ra_desktop::run::<Linux>(&arguments)
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("This program is for Linux.");
}
