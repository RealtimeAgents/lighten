//! What a policy was given and did at each of its steps, for whoever wants to run it again just as it was
//! (`ra_policy::replay`): kept only where the configuration asks for it. A step is 6 to 30 KB and a
//! policy takes ten and more a second, so the session's records have none of them. They are beside these, in
//! `session-TIME-steps`: a compressed file for each engine, which begins with the engine's own record and
//! has its policies too, so that it is whole by itself. Those of all sessions share one limit, past which
//! the oldest go; no record goes for them.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use flate2::Compression;
use flate2::read::MultiGzDecoder;
use flate2::write::GzEncoder;
use ra_model::{Hides, Passwords};
use serde_json::Value;

use super::{Anew, being_written, digits, files, folder_of, is_session, told};

/// How the folder beside a session's records is called that has them.
pub(super) const FOLDER: &str = "steps";
const NAME: [&str; 2] = ["policy-", ".jsonl.gz"];

/// While it is open whether a typed text is a password, so many steps at most wait to be written: up to a
/// minute of them.
const WAITING: usize = 600;

/// Writes those of one session, on the thread that writes its records.
pub(super) struct Steps {
    log: PathBuf,
    /// How many bytes those of all sessions may take together, 0 for as many as they like.
    most: u64,
    passwords: Passwords,
    /// How many passwords there had been when the files were last searched for them ([`Hides::ever`]).
    hidden: usize,
    waiting: Vec<Value>,
    /// `None` too when there is no room for the rest of it, or its task was deleted.
    file: Option<Writing>,
}

/// The file of the engine that steps now.
struct Writing {
    engine: u64,
    path: PathBuf,
    out: GzEncoder<File>,
    /// What all other files took when they were last looked at.
    others: Option<u64>,
}

impl Writing {
    /// Goes on at the end of the file at `path`: what is compressed in several goes is read as one.
    fn at(path: PathBuf, engine: u64) -> std::io::Result<Self> {
        let file = File::options().create(true).append(true).open(&path)?;
        Ok(Self {
            engine,
            path,
            out: GzEncoder::new(file, Compression::default()),
            others: None,
        })
    }
}

impl Steps {
    pub(super) fn new(log: &Path, max_mb: u32, passwords: Passwords) -> Self {
        Self {
            log: log.to_path_buf(),
            most: u64::from(max_mb) * 1_000_000,
            passwords,
            hidden: 0,
            waiting: Vec::new(),
            file: None,
        }
    }

    /// The next record of an engine's: that of the engine itself begins its file.
    pub(super) fn add(&mut self, record: Value) {
        let open = self.passwords.now().is_some_and(|now| now.open);
        if open && self.waiting.len() < WAITING {
            return self.waiting.push(record);
        }
        self.write_waiting();
        // One that cannot be written is lost; the session goes on.
        let _ = self.write(&record);
    }

    fn write_waiting(&mut self) {
        for record in std::mem::take(&mut self.waiting) {
            let _ = self.write(&record);
        }
    }

    fn write(&mut self, record: &Value) -> std::io::Result<()> {
        if record["event"] == "engine" {
            self.file = None;
            let engine = record["generation"].as_u64().unwrap_or_default();
            if let Some(folder) = folder_of(&self.log, FOLDER) {
                std::fs::create_dir_all(&folder)?;
                let path = folder.join(format!("{}{engine}{}", NAME[0], NAME[1]));
                self.file = Some(Writing::at(path, engine)?);
            }
        }
        let Some(file) = &mut self.file else {
            return Ok(());
        };
        let line = format!("{}\n", told(record, self.passwords.now().as_deref()));
        file.out.write_all(line.as_bytes())?;
        self.keep_to_the_limit()
    }

    /// Makes room for the file that is written by removing the oldest others. When it needs all the room
    /// there is by itself, no more is written to it: it still has all from its beginning on.
    fn keep_to_the_limit(&mut self) -> std::io::Result<()> {
        let Some(file) = self.file.as_mut().filter(|_| self.most > 0) else {
            return Ok(());
        };
        let own = file.out.get_ref().metadata()?.len();
        if (file.others).is_some_and(|others| own + others <= self.most) {
            return Ok(());
        }
        let others = others(&self.log, &file.path);
        let mut all = own + others.iter().map(|other| other.bytes).sum::<u64>();
        for other in others {
            if all <= self.most {
                break;
            }
            if other.may_go && std::fs::remove_file(&other.path).is_ok() {
                all -= other.bytes;
                // It stays while anything else lies in it.
                let _ = other.path.parent().map(std::fs::remove_dir);
            }
        }
        file.others = Some(all - own);
        if all > self.most {
            self.file = None;
        }
        Ok(())
    }

    /// It is known of a typed text whether it was a password: one that is new is taken out of what is
    /// written, and what waited for it is written.
    pub(super) fn settled(&mut self) {
        let now = self.passwords.now();
        if let Some(new) = now.as_ref().filter(|now| now.ever > self.hidden) {
            self.hidden = new.ever;
            self.hide(new);
        }
        if !now.is_some_and(|now| now.open) {
            self.write_waiting();
        }
    }

    fn hide(&mut self, new: &Hides) {
        // Closed first: it is read again, and another may take its place.
        let written = self.file.take().map(|file| (file.path, file.engine));
        let folder = folder_of(&self.log, FOLDER).unwrap_or_default();
        for path in files(&folder, is_steps).0 {
            if written_without(&path, new).is_err() {
                // Better none than one with a password in it.
                let _ = std::fs::remove_file(path);
            }
        }
        let written = written.filter(|(path, _)| path.exists());
        self.file = written.and_then(|(path, engine)| Writing::at(path, engine).ok());
    }

    /// Removes the files of the engines that these lines of the records tell of.
    pub(super) fn forget(&mut self, gone: &str) {
        self.write_waiting();
        let gone = engines(gone);
        self.file.take_if(|file| gone.contains(&file.engine));
        remove(&self.log, &gone);
    }

    /// Everything until now is in the file, and that can be read.
    pub(super) fn flush(&mut self) {
        if let Some(Writing {
            engine, path, out, ..
        }) = self.file.take()
            && out.finish().is_ok()
        {
            self.file = Writing::at(path, engine).ok();
        }
    }
}

/// The same where no session writes the records in `log`.
pub(super) fn forget(log: &Path, gone: &str) {
    remove(log, &engines(gone));
}

/// The numbers of the engines whose policies these lines tell of.
fn engines(lines: &str) -> BTreeSet<u64> {
    let engine = |line: &str| {
        let record: Value = serde_json::from_str(line).ok()?;
        let of_one = record["kind"] == "policy" || record["kind"] == "policy_event";
        record["generation"].as_u64().filter(|_| of_one)
    };
    let lines = lines.lines().filter(|line| line.contains("\"generation\""));
    lines.filter_map(engine).collect()
}

fn remove(log: &Path, engines: &BTreeSet<u64>) {
    let Some(folder) = folder_of(log, FOLDER).filter(|_| !engines.is_empty()) else {
        return;
    };
    for path in files(&folder, is_steps).0 {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if engine_of(&name).is_some_and(|engine| engines.contains(&engine)) {
            let _ = std::fs::remove_file(&path);
        }
    }
    let _ = std::fs::remove_dir(folder);
}

/// Whether a file of these is called so, or one that was to take its place when the app came to its end.
pub(super) fn is_steps(name: &str) -> bool {
    engine_of(name).is_some()
}

fn engine_of(name: &str) -> Option<u64> {
    let (engine, more) = name.strip_prefix(NAME[0])?.split_once(NAME[1])?;
    let ours = digits(engine) && (more.is_empty() || more.ends_with(".new"));
    engine.parse().ok().filter(|_| ours)
}

struct Other {
    path: PathBuf,
    bytes: u64,
    written: SystemTime,
    /// No other session is writing it.
    may_go: bool,
}

/// The files of all sessions beside `log`, but for `current`, the oldest first.
fn others(log: &Path, current: &Path) -> Vec<Other> {
    let dir = log.parent().unwrap_or(Path::new(""));
    let mut others = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let session = name.strip_suffix(FOLDER);
        let session = session.and_then(|name| name.strip_suffix('-'));
        let Some(session) = session.filter(|name| is_session(name)) else {
            continue;
        };
        let of = dir.join(format!("{session}.jsonl"));
        let may_go = of == log || !being_written(&of);
        for path in files(&entry.path(), is_steps).0 {
            if let Some(meta) = path.metadata().ok().filter(|_| path != current) {
                others.push(Other {
                    path,
                    bytes: meta.len(),
                    written: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                    may_go,
                });
            }
        }
    }
    others.sort_by_key(|other| other.written);
    others
}

fn lines(path: &Path) -> std::io::Result<impl Iterator<Item = std::io::Result<String>>> {
    Ok(BufReader::new(MultiGzDecoder::new(File::open(path)?)).lines())
}

/// Writes the file again without the passwords, if any is in it.
fn written_without(path: &Path, new: &Hides) -> std::io::Result<()> {
    let mut any = false;
    for line in lines(path)? {
        any |= new.are_in(&line?);
    }
    if !any {
        return Ok(());
    }
    let (anew, file) = Anew::beside(path)?;
    let mut out = GzEncoder::new(file, Compression::default());
    for line in lines(path)? {
        let mut line = line?;
        if new.are_in(&line) {
            line = told(&serde_json::from_str(&line)?, Some(new)).to_string();
        }
        out.write_all((line + "\n").as_bytes())?;
    }
    // Closed first: Windows does not move a file that is open here.
    drop(out.finish()?);
    anew.replaces()
}
