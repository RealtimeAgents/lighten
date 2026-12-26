//! What an `open` names: an app, a file or a web page.

use std::path::{Path, PathBuf};

/// An app the user has.
#[derive(Debug, Clone, PartialEq)]
pub struct App {
    /// What a shell starts it by.
    pub start: String,
    /// The id a frame reports for it, where that is known before it runs.
    pub id: Option<String>,
    /// What the system shows it as, first; then the names it has whatever language that is in.
    pub names: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    App(App),
    File(PathBuf),
    Web(String),
}

/// Which window of a running app an open goes to, among the app's own as `(window, process)`, front
/// to back: the one that is asked for, else the topmost of the first process of `prefer` that has
/// one, else the topmost of all. The system would take any copy of an app that runs more than once.
pub fn window_of(windows: &[(u32, i64)], prefer: &[i64], window: Option<u32>) -> Option<u32> {
    let of = |pid: &i64| windows.iter().find(|(_, one)| one == pid);
    let asked = windows.iter().find(|(one, _)| Some(*one) == window);
    let found = asked.or_else(|| prefer.iter().find_map(of));
    found.or(windows.first()).map(|(window, _)| *window)
}

/// What `target` is, and with `within` the app to open it in; or why nothing is opened.
pub fn resolve(
    target: &str,
    within: Option<&str>,
    apps: &[App],
    home: &Path,
    exists: impl Fn(&Path) -> bool,
) -> Result<(Target, Option<App>), String> {
    let target = target.trim();
    let what = match () {
        () if is_path(target) => {
            let path = at(target, home);
            match exists(&path) {
                true => Target::File(path),
                false => return Err(format!("there is nothing at {target}")),
            }
        }
        () if target.contains(':') => {
            let (scheme, rest) = target.split_once(':').expect("it has one");
            let scheme = scheme.to_lowercase();
            let host = rest
                .strip_prefix("//")
                .is_some_and(|rest| !rest.is_empty() && !rest.starts_with(['/', '?', '#']));
            if !["http", "https"].contains(&scheme.as_str()) || !host {
                return Err(format!(
                    "only http and https addresses are opened, not {scheme}:"
                ));
            }
            Target::Web(target.to_string())
        }
        () => Target::App(app(target, apps)?),
    };
    let within = match (&what, within) {
        (Target::App(_), _) | (_, None) => None,
        (_, Some(within)) => Some(app(within, apps)?),
    };
    Ok((what, within))
}

fn at(path: &str, home: &Path) -> PathBuf {
    match path.strip_prefix('~') {
        Some(rest) => home.join(rest.trim_start_matches(['/', '\\'])),
        None => PathBuf::from(path),
    }
}

/// The file or folder that `target` names, when it is a path.
pub fn file(target: &str, home: &Path) -> Option<PathBuf> {
    let target = target.trim();
    is_path(target).then(|| at(target, home))
}

/// `/tmp`, `~/notes`, `C:\Users` or `\\server\share`.
pub fn is_path(target: &str) -> bool {
    let mut letters = target.chars();
    let drive = letters.next().is_some_and(|c| c.is_ascii_alphabetic())
        && letters.next() == Some(':')
        && letters.next().is_none_or(|c| c == '\\' || c == '/');
    drive || target.starts_with(['/', '~']) || target.starts_with(r"\\")
}

fn app(name: &str, apps: &[App]) -> Result<App, String> {
    let wanted = name.trim().to_lowercase();
    let bare = wanted.strip_suffix(".exe").unwrap_or(&wanted);
    let is = |name: &String| name.to_lowercase() == bare;
    let id = |app: &&App| {
        app.id
            .as_ref()
            .is_some_and(|id| id.to_lowercase() == wanted)
    };
    let shown = |app: &&App| app.names.first().is_some_and(is);
    if let Some(app) = apps.iter().find(id).or_else(|| apps.iter().find(shown)) {
        return Ok(app.clone());
    }
    // Two may have a program of one name.
    let own: Vec<&App> = apps.iter().filter(|app| app.names.iter().any(is)).collect();
    if let [one] = own.as_slice() {
        return Ok((*one).clone());
    }
    // Models write "Excel" for Microsoft Excel: a name that is the last whole words of exactly one
    // app's name opens that app.
    let words: Vec<&str> = bare.split_whitespace().collect();
    let ends = |app: &&App| {
        app.names.iter().any(|name| {
            let name = name.to_lowercase();
            let all: Vec<&str> = name.split_whitespace().collect();
            all.len() > words.len() && all.ends_with(&words)
        })
    };
    let ending: Vec<&App> = apps.iter().filter(ends).collect();
    let ending = if ending.is_empty() { own } else { ending };
    match ending.as_slice() {
        [one] => Ok((*one).clone()),
        [] => Err(format!("no installed app is called {name}")),
        many => {
            let names: Vec<_> = many.iter().filter_map(|app| app.names.first()).collect();
            let names: Vec<&str> = names.into_iter().map(String::as_str).collect();
            Err(format!(
                "several installed apps are called {name} or end with it: {}; name the one to open",
                names.join(", ")
            ))
        }
    }
}

/// The names that are in the name of a program's file or of a package, such as `WindowsCalculator`
/// or `Microsoft.WindowsCalculator`: the last part as it is, and in words.
pub fn names_in(name: &str) -> Vec<String> {
    let name = name.rsplit('.').next().unwrap_or(name);
    let letters: Vec<char> = name.replace(['_', '-'], " ").chars().collect();
    let mut words = String::new();
    for (at, letter) in letters.iter().enumerate() {
        let before = at.checked_sub(1).map(|at| letters[at]);
        let after = letters.get(at + 1);
        // `snippingTool` and `NVIDIAControl`: a word begins at the capital before small letters.
        let begins = letter.is_uppercase()
            && before.is_some_and(|before| {
                before.is_lowercase()
                    || before.is_uppercase() && after.is_some_and(|after| after.is_lowercase())
            });
        if begins {
            words.push(' ');
        }
        words.push(*letter);
    }
    let mut names = vec![name.to_string(), words];
    names.dedup();
    names.retain(|name| !name.trim().is_empty());
    names
}
