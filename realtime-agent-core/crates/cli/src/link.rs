//! `lighten link`: a link to this program, which is inside the app, in a folder where the
//! user's terminal looks for commands. The app's Settings runs it, and shows what it says.

#[cfg(unix)]
use std::path::{Path, PathBuf};

#[cfg(unix)]
use ra_protocol::mcp::COMMAND as NAME;

/// The folders for commands of the user's own, the best first. Others in a `PATH` belong to a tool
/// that may empty them, such as a version of Node.js.
#[cfg(unix)]
const FOLDERS: [&str; 4] = [
    "~/.local/bin",
    "~/bin",
    "/usr/local/bin",
    "/opt/homebrew/bin",
];

/// Makes the link, or says why not and what to type instead. Returns what to tell the user.
#[cfg(unix)]
pub async fn link() -> Result<String, String> {
    let own = std::env::current_exe().and_then(|own| own.canonicalize());
    let own = own.map_err(|error| format!("this program cannot tell where it is: {error}"))?;
    let path = ra_cli_agent::process::login_path().await;
    let home = dirs::home_dir().unwrap_or_default();
    let mut why = String::new();
    for folder in FOLDERS {
        let folder = match folder.strip_prefix("~/") {
            Some(rest) => home.join(rest),
            None => PathBuf::from(folder),
        };
        if !std::env::split_paths(&path).any(|known| known == folder) {
            continue;
        }
        let place = folder.join(NAME);
        match put(&own, &place) {
            Ok(()) => {
                return Ok(format!(
                    "`{NAME}` is there: {}. Open a new terminal window and type `{NAME} status`.",
                    place.display()
                ));
            }
            Err(error) => why.push_str(&format!("{}: {error}\n", place.display())),
        }
    }
    let why = match why.is_empty() {
        true => "none of the usual folders is in your PATH\n".to_string(),
        false => why,
    };
    Err(format!(
        "the command could not be added.\n{why}To add it yourself, type this in a terminal:\n\
         sudo mkdir -p /usr/local/bin && sudo ln -sf '{}' /usr/local/bin/{NAME}",
        own.display()
    ))
}

/// Puts the link at `place`, in place of one to another copy of the app or to nothing. Any other
/// program of that name is left alone.
#[cfg(unix)]
fn put(own: &Path, place: &Path) -> Result<(), String> {
    if let Ok(found) = place.symlink_metadata() {
        let to = place.read_link().unwrap_or_default();
        if to == own {
            return Ok(());
        }
        let of_the_app = to.ends_with(Path::new("Contents/MacOS").join(NAME));
        if !found.is_symlink() || (place.exists() && !of_the_app) {
            return Err(format!(
                "another program is called `{NAME}`, which is left alone"
            ));
        }
        std::fs::remove_file(place).map_err(|error| error.to_string())?;
    }
    std::os::unix::fs::symlink(own, place).map_err(|error| error.to_string())
}

#[cfg(not(unix))]
pub async fn link() -> Result<String, String> {
    let own = std::env::current_exe().unwrap_or_default();
    let folder = own.parent().unwrap_or(&own);
    Err(format!(
        "the app adds the command: Settings, Advanced, \"Terminal command lighten\". Or add this folder \
         to your PATH yourself: {}",
        folder.display()
    ))
}
