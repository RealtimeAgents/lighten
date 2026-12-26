//! The agent's process: what starts it, what it is given of this process's environment, and its
//! end together with everything it started.

#[cfg(unix)]
use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Stdio;
#[cfg(unix)]
use std::time::Duration;

use tokio::process::{Child, Command};

/// What the agent gets of this process's environment, besides a `PATH`: who the user is and
/// where their files are, which is how it finds their login with it. Nothing else is passed on:
/// this process holds the keys of the user's models.
#[cfg(unix)]
pub const PASSED: [&str; 8] = [
    "HOME", "USER", "LOGNAME", "SHELL", "TMPDIR", "LANG", "LC_ALL", "LC_CTYPE",
];
/// Windows' own programs do not start without the system's folders, either.
#[cfg(windows)]
pub const PASSED: [&str; 20] = [
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "USERNAME",
    "USERDOMAIN",
    "APPDATA",
    "LOCALAPPDATA",
    "TEMP",
    "TMP",
    "LANG",
    "SystemRoot",
    "SystemDrive",
    "windir",
    "ComSpec",
    "PATHEXT",
    "ProgramData",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramW6432",
    "PROCESSOR_ARCHITECTURE",
];

/// Where programs are looked for when the login shell does not say, after this process's own
/// `PATH`.
#[cfg(unix)]
const USUAL_FOLDERS: [&str; 3] = ["/opt/homebrew/bin", "/usr/local/bin", "~/.local/bin"];
/// On Windows, where there is no login shell to ask.
#[cfg(windows)]
const USUAL_FOLDERS: [&str; 2] = ["~/AppData/Roaming/npm", "~/.local/bin"];

/// How long the login shell may take to say its `PATH`.
#[cfg(unix)]
const SHELL_TAKES: Duration = Duration::from_secs(5);

/// Printed before the `PATH`, after whatever the shell's start-up files print.
#[cfg(unix)]
const MARK: &str = "realtime-agent-path";

/// `path` with a leading `~` as the user's home folder.
pub fn at_home(path: &str) -> PathBuf {
    match (path.strip_prefix('~'), std::env::home_dir()) {
        (Some(""), Some(home)) => home,
        (Some(rest), Some(home)) if rest.starts_with(std::path::is_separator) => {
            home.join(&rest[1..])
        }
        _ => PathBuf::from(path),
    }
}

/// A command line in its words, as a shell splits it: at spaces, but not in quotes or after a
/// backslash. On Windows a backslash is a letter like any other: the paths there are full of them.
pub(crate) fn words(command: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('\''), c) => word.get_or_insert_default().push(c),
            (_, '\\') if cfg!(unix) => match chars.next() {
                Some(c) => word.get_or_insert_default().push(c),
                None => return Err("it ends in a backslash".into()),
            },
            (Some(_), c) => word.get_or_insert_default().push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (None, c) if c.is_whitespace() => words.extend(word.take()),
            (None, c) => word.get_or_insert_default().push(c),
        }
    }
    if quote.is_some() {
        return Err("a quote is not closed".into());
    }
    words.extend(word);
    Ok(words)
}

/// A program in a session of its own, so that no terminal of ours is its terminal (on Windows:
/// that opens no console window), with only [`PASSED`] of our environment.
pub(crate) fn command(program: &str, path: &str) -> Command {
    let mut command = Command::new(program);
    command.env_clear().env("PATH", path).kill_on_drop(true);
    for name in PASSED {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    #[cfg(windows)]
    command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    // SAFETY: setsid is safe to call between fork and exec, and touches no memory.
    #[cfg(unix)]
    unsafe {
        command.pre_exec(|| match libc::setsid() {
            -1 => Err(std::io::Error::last_os_error()),
            _ => Ok(()),
        });
    }
    command
}

/// The `PATH` of the user's login shell. An app started from the Dock has only the system's
/// folders in its own, and what the user installed is in none of them.
pub async fn login_path() -> String {
    let own = std::env::var("PATH").unwrap_or_default();
    #[cfg(unix)]
    if let Ok(shell) = std::env::var("SHELL") {
        let mut asked = command(&shell, &own);
        asked
            .args(["-i", "-l", "-c", &format!("echo {MARK}; printenv PATH")])
            .stdin(Stdio::null())
            .stderr(Stdio::null());
        if let Ok(Ok(said)) = tokio::time::timeout(SHELL_TAKES, asked.output()).await {
            let said = String::from_utf8_lossy(&said.stdout);
            if let Some((_, path)) = said.rsplit_once(MARK) {
                return path.trim().to_string();
            }
        }
    }
    let usual = USUAL_FOLDERS.map(|folder| at_home(folder).display().to_string());
    let between = if cfg!(windows) { ";" } else { ":" };
    format!("{own}{between}{}", usual.join(between))
}

/// What starts a process: a program, by its name or its path, its arguments, and what it is told in a
/// variable beside [`PASSED`].
pub(crate) struct Program {
    pub(crate) name: String,
    pub(crate) arguments: Vec<String>,
    pub(crate) told: Option<(String, String)>,
}

impl Program {
    /// The one of a command as typed in a terminal.
    pub(crate) fn of(command_line: &str) -> Result<Self, String> {
        let words = words(command_line);
        let mut words = words.map_err(|why| format!("its command cannot be read: {why}"))?;
        if words.is_empty() {
            return Err("it has no command".into());
        }
        Ok(Self {
            name: words.remove(0),
            arguments: words,
            told: None,
        })
    }

    /// An error is in words for the user and the model. The process ends when what this gives is
    /// dropped.
    pub(crate) fn start(&self, folder: &str, path: &str) -> Result<Child, String> {
        let folder = at_home(folder);
        if !folder.is_dir() {
            return Err(format!("its folder {} is not there", folder.display()));
        }
        let program = at_home(&self.name).display().to_string();
        // Many of them are scripts (`.cmd`), which the system does not find by the bare name.
        #[cfg(windows)]
        let program = match which::which_in(&program, Some(path), &folder) {
            Ok(found) => found.display().to_string(),
            Err(_) => program,
        };
        command(&program, path)
            .args(&self.arguments)
            .envs(self.told.clone())
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::NotFound => format!(
                    "the command `{program}` was not found. It has to be installed, or its full \
                     path given in Settings. It was looked for in {path}"
                ),
                _ => format!("the command `{program}` did not start: {error}"),
            })
    }
}

/// Starts a command in its folder, looking for its program in `path`, which [`login_path`] once gave. An
/// error is in words for the user and the model. It ends when what this gives is dropped.
pub fn start_with(command_line: &str, folder: &str, path: &str) -> Result<Child, String> {
    Program::of(command_line)?.start(folder, path)
}

/// Where a program is on this computer, by its name or its path, looked for in `path`, which
/// [`login_path`] gave. None when it is not there.
pub(crate) fn find(program: &str, path: &str) -> Option<PathBuf> {
    which::which_in(at_home(program), Some(path), "/").ok()
}

/// A process and what it started, as they were when this was read.
#[cfg(windows)]
pub(crate) use crate::family_windows::Family;
#[cfg(windows)]
pub use crate::family_windows::parents;

/// A process and what it started, as they were when this was read.
#[cfg(unix)]
#[derive(Default)]
pub(crate) struct Family {
    members: HashSet<i32>,
    /// The process groups led by one of them: a group's other members may have lost their
    /// parent, and with it their place in the family.
    groups: HashSet<i32>,
}

#[cfg(unix)]
impl Family {
    pub(crate) async fn of(root: u32) -> Self {
        let root = root as i32;
        let listed = Command::new("ps")
            .args(["-A", "-o", "pid=,ppid=,pgid="])
            .output()
            .await
            .map(|listed| String::from_utf8_lossy(&listed.stdout).into_owned())
            .unwrap_or_default();
        let processes: Vec<[i32; 3]> = listed
            .lines()
            .filter_map(|line| {
                let mut numbers = line.split_whitespace().map(str::parse);
                Some([
                    numbers.next()?.ok()?,
                    numbers.next()?.ok()?,
                    numbers.next()?.ok()?,
                ])
            })
            .collect();
        // It leads a group of its own from the start.
        let mut family = Self {
            members: HashSet::from([root]),
            groups: HashSet::from([root]),
        };
        loop {
            let before = family.members.len();
            for [id, parent, group] in &processes {
                if family.members.contains(parent) && family.members.insert(*id) && id == group {
                    family.groups.insert(*group);
                }
            }
            if family.members.len() == before {
                return family;
            }
        }
    }

    pub(crate) fn kill(&self) {
        for group in &self.groups {
            // SAFETY: a signal to processes of the user's, which touches no memory of ours.
            unsafe { libc::killpg(*group, libc::SIGKILL) };
        }
        for id in &self.members {
            // SAFETY: as above.
            unsafe { libc::kill(*id, libc::SIGKILL) };
        }
    }
}
