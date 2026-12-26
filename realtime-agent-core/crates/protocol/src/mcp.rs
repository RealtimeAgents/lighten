//! Where the app serves MCP to the programs of its user, and the command that comes with it.

use std::path::{Path, PathBuf};

use crate::app_files::AppFile;

/// What the app is called where one types: its command in a terminal, and its name among the MCP
/// servers of another program.
pub const COMMAND: &str = "lighten";

/// The command, of the app whose program is in `folder`: beside it; on Windows in a folder of its own,
/// for there `lighten.exe` and the app's `Lighten.exe` are one name.
pub fn command(folder: &Path) -> PathBuf {
    match cfg!(windows) {
        true => folder.join("bin").join(format!("{COMMAND}.exe")),
        false => folder.join(COMMAND),
    }
}

/// What the app's own command calls itself, as a client of the app.
pub const TERMINAL: &str = "the terminal";

/// Of the app whose files are in `folder`: a socket there; on Windows a pipe called after it, for the
/// pipes of all users are in one place.
pub fn place(folder: &Path) -> PathBuf {
    match cfg!(windows) {
        true => {
            let name = folder.display().to_string().replace(['\\', '/'], "-");
            PathBuf::from(format!(r"\\.\pipe\{name}-mcp"))
        }
        false => AppFile::Mcp.within(folder),
    }
}
