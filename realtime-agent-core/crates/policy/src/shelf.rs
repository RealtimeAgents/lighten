//! What the user may do with what is kept, policies ([`crate::kept`]) and tools ([`crate::tools`])
//! alike: see all there is, its code and its older versions; switch it off, and then no model is
//! offered it; go back to an older version; remove it. A policy that runs has its text already, and
//! nothing here touches it.
//!
//! Off is a line `/// off` in the file itself, among the `///` lines it begins with, where whoever
//! opens the folder sees it. A name is one of a file that is there, and never a path.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::kept::{self, Kept};
use crate::tools::{self, Tool};
use crate::{MOST_SOURCE, tools::OLDER_KEPT};

const OFF: &str = "/// off";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Policy,
    Tool,
}

impl Kind {
    /// Where they are, in the tools' folder `tools`.
    fn folder(self, tools: &Path) -> PathBuf {
        match self {
            Self::Policy => kept::folder(tools),
            Self::Tool => tools.into(),
        }
    }

    fn read(self, name: &str, file: &str) -> Option<Says> {
        Some(match self {
            Self::Policy => Says::Policy(Told::of(Kept::read(name, file)?)),
            Self::Tool => {
                let Tool { about, by, .. } = Tool::read(name, file)?;
                let (call, does) = about.split_once('\n').unwrap_or((&about, ""));
                Says::Tool {
                    call: call.into(),
                    does: does.into(),
                    by,
                }
            }
        })
    }
}

/// What a file says of itself.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Says {
    Policy(Told),
    Tool {
        call: String,
        does: String,
        /// The model that wrote it, the day and the task.
        by: String,
    },
}

/// A policy without its code.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Told {
    pub id: String,
    pub title: String,
    /// What it was asked for.
    pub wanted: String,
    /// How it stood at last, in its own words.
    pub did: Option<String>,
    /// The best it did, by its own measure, and what it did on average in so many rounds, where they
    /// are enough to say so.
    pub score: Option<f64>,
    pub rounds: usize,
    pub mean: Option<f64>,
    pub ran_s: u64,
    /// The model that wrote it, and the day.
    pub by: String,
    /// The day a policy last began from it, or else the one it was kept on.
    pub used: Option<String>,
    /// What its last change was for, as its writer said it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed: Option<String>,
    /// Which save of it this is, the first being 1. It stays with it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<u32>,
}

impl Told {
    pub fn of(kept: Kept) -> Self {
        Self {
            mean: kept.average(),
            id: kept.id,
            title: kept.title,
            wanted: kept.wanted,
            did: kept.did,
            score: kept.score,
            rounds: kept.rounds,
            ran_s: kept.ran_s,
            by: kept.by,
            used: kept.used,
            changed: kept.changed,
            number: kept.number,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Item {
    pub name: String,
    /// Models are offered it.
    pub on: bool,
    #[serde(flatten)]
    pub says: Says,
    /// Those from before that stay beside it, the newest first.
    pub older: Vec<Older>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Older {
    /// 1 for the one just before it.
    pub version: usize,
    #[serde(flatten)]
    pub says: Says,
}

/// All of a kind in the tools' folder `tools`, the newest first.
pub fn all(kind: Kind, tools: &Path) -> Vec<Item> {
    let folder = kind.folder(tools);
    let item = |(name, file): (String, String)| {
        let numbers = numbers(&folder, &name);
        let read = |version: usize, file: &str| {
            let mut says = kind.read(&name, file)?;
            if let Says::Policy(policy) = &mut says {
                policy.number = numbers.get(&version).copied();
            }
            Some(says)
        };
        let says = read(0, &file)?;
        let older = (1..=OLDER_KEPT).filter_map(|version| {
            let file = std::fs::read_to_string(place(&folder, &name, version)).ok()?;
            let says = read(version, &file)?;
            Some(Older { version, says })
        });
        Some(Item {
            on: !is_off(&file),
            says,
            older: older.collect(),
            name,
        })
    };
    let shipped = |name: &str| kind == Kind::Tool && tools::is_shipped(name);
    let files = files(&folder).filter(|(name, _)| !shipped(name));
    files.filter_map(item).collect()
}

/// A policy that waits for the user to say whether it is kept.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Waiting {
    pub name: String,
    #[serde(flatten)]
    pub policy: Told,
    /// The one whose place it would take.
    pub before: Option<Told>,
    /// For so many days it still waits; then it is gone.
    pub days_left: u64,
}

/// For how many days one waits where nothing says otherwise.
pub const WAITS_DAYS: u64 = 30;
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Those that wait, in the tools' folder `tools`, the newest first. What has waited for `days` is
/// deleted.
pub fn waiting(tools: &Path, days: u64) -> Vec<Waiting> {
    let folder = kept::folder(tools);
    let mut all: Vec<(SystemTime, Waiting)> = (every(&folder))
        .filter(|(path, _)| path.to_str().is_some_and(|path| path.ends_with(WAITS)))
        .filter_map(|(path, policy)| {
            let since = std::fs::metadata(&path).ok()?.modified().ok()?;
            let waited = since
                .elapsed()
                .map_or(0, |waited| waited.as_secs() / DAY.as_secs());
            if waited >= days {
                let _ = std::fs::remove_file(&path);
                return None;
            }
            let before = std::fs::read_to_string(place(&folder, &policy.name, 0)).ok();
            let before = before.filter(|file| !is_off(file));
            let before = before.and_then(|file| Kept::read(&policy.name, &file));
            let waiting = Waiting {
                name: policy.name.clone(),
                before: before.map(Told::of),
                policy: Told::of(policy),
                days_left: days - waited,
            };
            Some((since, waiting))
        })
        .collect();
    all.sort_by(|(a, one), (b, other)| b.cmp(a).then_with(|| one.name.cmp(&other.name)));
    all.into_iter().map(|(_, waiting)| waiting).collect()
}

/// The user has said whether the policy of this name that waits is kept: then it takes the place of the
/// one of that name, is on whatever that was, and its tools are kept with it; else it is gone.
pub fn decide(tools: &Path, name: &str, keeps: bool) -> Result<(), String> {
    let folder = kept::folder(tools);
    // A name of one that is there, and never a path.
    let mut all = every(&folder);
    let path = waits(&folder, name);
    let Some((_, policy)) = all.find(|(one, _)| *one == path) else {
        return Err(format!("no policy of the name {name} waits"));
    };
    let go = || {
        if keeps {
            let file = std::fs::read_to_string(&path)?;
            tools::keep(&policy.source, tools, &policy.by)?;
            let file = next(&folder, name, &stays(&folder, name, &file))?;
            tools::put(&folder, name, &file)?;
            rewrite(&place(&folder, name, 0), |file| switched(file, true))?;
        }
        std::fs::remove_file(&path)
    };
    go().map_err(|error| wrong(&path, &error))
}

/// Gives the kept policy of this name another title. It stays as new or old as it was.
pub fn rename(tools: &Path, name: &str, title: &str) -> Result<(), String> {
    let title = kept::title(title);
    if title.is_empty() {
        return Err("a policy needs a name".into());
    }
    let path = place(&there(Kind::Policy, tools, name)?, name, 0);
    let write = rewrite(&path, |file| kept::with_line(file, "title", &title));
    write.map_err(|error| wrong(&path, &error))
}

/// Which save each of its versions is, by their places. Older files do not say so: they are counted
/// from the oldest that is there.
fn numbers(folder: &Path, name: &str) -> BTreeMap<usize, u32> {
    let mut last = 0;
    let there = (0..=OLDER_KEPT).rev().filter_map(|version| {
        let file = std::fs::read_to_string(place(folder, name, version)).ok()?;
        last = Kept::read(name, &file)?.number.unwrap_or(last + 1);
        Some((version, last))
    });
    there.collect()
}

/// Where the save of this number of a policy is now, as [`back`] and [`file_of`] take it: every save and
/// every step back gives the others new places, and none another number.
pub fn version(tools: &Path, name: &str, number: u32) -> Result<usize, String> {
    let folder = there(Kind::Policy, tools, name)?;
    let mut all = numbers(&folder, name).into_iter();
    all.find(|(_, one)| *one == number)
        .map(|(version, _)| version)
        .ok_or_else(|| format!("version {number} of {name} is not there any more"))
}

fn numbered(file: &str, number: u32) -> String {
    kept::with_line(file, "number", &number.to_string())
}

/// Has each version of the policy of this name say its number, before they change places or the oldest
/// goes. Gives the highest there ever was: whatever is the newest, that one is still there.
fn number(folder: &Path, name: &str) -> std::io::Result<u32> {
    let there = numbers(folder, name);
    for (version, number) in &there {
        rewrite(&place(folder, name, *version), |file| {
            numbered(file, *number)
        })?;
    }
    Ok(there.values().max().copied().unwrap_or_default())
}

/// `file` with the number of the next save of the policy of this name.
pub(crate) fn next(folder: &Path, name: &str, file: &str) -> std::io::Result<String> {
    Ok(numbered(file, number(folder, name)? + 1))
}

/// The file `file` of a policy, with the title and the id of the one of this name there is now.
fn stays(folder: &Path, name: &str, file: &str) -> String {
    let now = std::fs::read_to_string(place(folder, name, 0)).ok();
    let now = now.and_then(|now| Kept::read(name, &now));
    now.map_or_else(
        || file.into(),
        |now| kept::with_line(&kept::with_line(file, "title", &now.title), "id", &now.id),
    )
}

const WAITS: &str = ".new.js";

/// The file of a policy that waits for the user's word.
pub(crate) fn waits(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("{name}{WAITS}"))
}

/// Every policy there is in the policies' folder `folder`, kept or waiting, with its file.
pub(crate) fn every(folder: &Path) -> impl Iterator<Item = (PathBuf, Kept)> + use<> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    files.filter_map(|file| {
        let path = file.path();
        let whole = path.file_name()?.to_str()?;
        let name = whole.strip_suffix(WAITS).or(whole.strip_suffix(".js"))?;
        // `NAME.1.js` is an older one.
        let is_one = !name.contains('.');
        let read = |path: &Path| Kept::read(name, &std::fs::read_to_string(path).ok()?);
        let policy = is_one.then(|| read(&path))??;
        Some((path, policy))
    })
}

/// Changes what a file says, which stays as new or old as it was.
pub(crate) fn rewrite(path: &Path, to: impl Fn(&str) -> String) -> std::io::Result<()> {
    let file = std::fs::read_to_string(path)?;
    let new = to(&file);
    if new == file {
        return Ok(());
    }
    let written = std::fs::metadata(path)?.modified()?;
    whole(path, &new, Some(written))
}

/// Writes a file whole or not at all: what is there stays until the new one is on the disk.
pub(crate) fn whole(path: &Path, text: &str, as_of: Option<SystemTime>) -> std::io::Result<()> {
    std::fs::rename(beside(path, text, as_of)?, path)
}

/// Writes what is to take the place of `path` next to it, and gives where that is. No name of ours ends so.
pub(crate) fn beside(
    path: &Path,
    text: &str,
    as_of: Option<SystemTime>,
) -> std::io::Result<PathBuf> {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".part");
    let new = path.with_file_name(name);
    let mut file = File::create(&new)?;
    file.write_all(text.as_bytes())?;
    if let Some(time) = as_of {
        file.set_modified(time)?;
    }
    file.sync_all()?;
    Ok(new)
}

/// The names of the tools that ship: nobody switches or removes these.
pub fn shipped() -> Vec<String> {
    let shipped = tools::list(None).into_iter();
    shipped.map(|tool| tool.name).collect()
}

/// Its file, as it is now.
pub fn file(kind: Kind, tools: &Path, name: &str) -> Result<String, String> {
    let path = path(kind, tools, name, 0)?;
    std::fs::read_to_string(&path).map_err(|error| wrong(&path, &error))
}

/// Where the file of its older version of this number is, or with 0 of the one as it is now.
pub fn path(kind: Kind, tools: &Path, name: &str, version: usize) -> Result<PathBuf, String> {
    Ok(place(&there(kind, tools, name)?, name, version))
}

/// Switches it on or off. It stays as new or old as it was.
pub fn switch(kind: Kind, tools: &Path, name: &str, on: bool) -> Result<(), String> {
    let path = place(&there(kind, tools, name)?, name, 0);
    rewrite(&path, |file| switched(file, on)).map_err(|error| wrong(&path, &error))
}

/// Goes back to the older version of this number. The one there now stays beside it, as the newest of
/// those, and is on or off as before.
pub fn back(kind: Kind, tools: &Path, name: &str, version: usize) -> Result<(), String> {
    let folder = there(kind, tools, name)?;
    if !(1..=OLDER_KEPT).contains(&version) {
        return Err(format!("there is no older version {version} of {name}"));
    }
    let path = place(&folder, name, version);
    let go = || {
        // One that comes back is the save it was.
        if kind == Kind::Policy {
            number(&folder, name)?;
        }
        let file = std::fs::read_to_string(&path)?;
        let file = match kind {
            Kind::Policy => stays(&folder, name, &file),
            Kind::Tool => file,
        };
        tools::put_from(&folder, name, &file, Some(version))
    };
    go().map_err(|error| wrong(&path, &error))
}

/// Removes it, with its older versions.
pub fn remove(kind: Kind, tools: &Path, name: &str) -> Result<(), String> {
    let folder = there(kind, tools, name)?;
    // The newest last: until then all of it is there.
    let places = (0..=OLDER_KEPT).rev();
    for path in places.map(|version| place(&folder, name, version)) {
        if path.exists() {
            std::fs::remove_file(&path).map_err(|error| wrong(&path, &error))?;
        }
    }
    Ok(())
}

fn wrong(path: &Path, error: &std::io::Error) -> String {
    format!("{}: {error}", path.display())
}

/// The folder of the one of this name, when it is there.
fn there(kind: Kind, tools: &Path, name: &str) -> Result<PathBuf, String> {
    let folder = kind.folder(tools);
    match files(&folder).any(|(one, _)| one == name) {
        true => Ok(folder),
        false => Err(format!("nothing of the name {name} is kept")),
    }
}

/// The file of a name in its folder, or an older version of it.
pub(crate) fn place(folder: &Path, name: &str, version: usize) -> PathBuf {
    folder.join(match version {
        0 => format!("{name}.js"),
        version => format!("{name}.{version}.js"),
    })
}

/// What is kept in a folder by its name, each with its file, the newest first, read as it is asked
/// for.
pub(crate) fn files(folder: &Path) -> impl Iterator<Item = (String, String)> + use<> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut files: Vec<(SystemTime, String, PathBuf)> = files
        .filter_map(|file| {
            let path = file.path();
            let name = path.file_name()?.to_str()?.strip_suffix(".js")?.to_string();
            let about = file.metadata().ok()?;
            // `NAME.1.js` is an older one; and what is longer than any that could run is none of ours.
            let ours = !name.contains('.') && about.len() <= 2 * MOST_SOURCE as u64;
            ours.then_some((about.modified().ok()?, name, path))
        })
        .collect();
    files.sort_by(|(a, one, _), (b, other, _)| b.cmp(a).then_with(|| one.cmp(other)));
    (files.into_iter())
        .filter_map(|(_, name, path)| Some((name, std::fs::read_to_string(path).ok()?)))
}

fn is_doc(line: &str) -> bool {
    line.trim_start().starts_with("///")
}

/// Whether the user switched it off.
pub(crate) fn is_off(file: &str) -> bool {
    let first = file.lines().skip_while(|line| !is_doc(line));
    first
        .take_while(|line| is_doc(line))
        .any(|line| line.trim() == OFF)
}

/// The file, switched on or off.
pub(crate) fn switched(file: &str, on: bool) -> String {
    let mut lines: Vec<&str> = file.split_inclusive('\n').collect();
    let first = lines.iter().position(|line| is_doc(line));
    let first = first.unwrap_or(lines.len());
    let docs = lines[first..].iter().take_while(|line| is_doc(line));
    let last = first + docs.count();
    let docs = lines[first..last].iter().copied();
    let docs = docs.filter(|line| line.trim() != OFF);
    let off = (!on).then_some("/// off\n");
    let docs: Vec<&str> = off.into_iter().chain(docs).collect();
    lines.splice(first..last, docs);
    lines.concat()
}
