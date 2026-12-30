//! The program for a terminal: one task, or a test of what this computer lets the app do.

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.first().map(String::as_str) {
        Some("--run-task") => ra_shell::terminal::run::<ra_win::here::Windows>(&arguments),
        Some("--self-test") => ra_win::self_test::run(arguments.get(1).map(String::as_str)),
        _ => {
            eprintln!(
                "ra-desktop --run-task TEXT [--out FILE] [--limit SECONDS] [--model NAME]\n\
                 \x20              [--policy off|JSON] [--pre-authorized] [--at-once] [--folder FOLDER]\n\
                 ra-desktop --self-test {}",
                ra_win::self_test::NAMES
            );
            std::process::ExitCode::from(2)
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("This program is for Windows.");
}
