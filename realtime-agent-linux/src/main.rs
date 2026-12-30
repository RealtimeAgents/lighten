//! The program for a terminal: one task, or a test of what this computer lets the app do.

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    use ra_linux::{here::Linux, self_test, x11::let_go};
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.first().map(String::as_str) {
        Some("--run-task") => ra_shell::terminal::run::<Linux>(&arguments),
        Some("--self-test") => self_test::run(arguments.get(1).map(String::as_str)),
        Some(let_go::FLAG) => let_go::run(),
        _ => {
            eprintln!(
                "ra-desktop --run-task TEXT [--out FILE] [--limit SECONDS] [--model NAME]\n\
                 \x20              [--policy off|JSON] [--pre-authorized] [--at-once] [--folder FOLDER]\n\
                 ra-desktop --self-test {}",
                self_test::NAMES
            );
            std::process::ExitCode::from(2)
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("This program is for Linux.");
}
