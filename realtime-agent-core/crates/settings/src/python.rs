//! Teams that the user has in Python files (docs/extend/python.md, `ra_python`), in the folder
//! with the files that pick one. A class is called by its own id, `@` and the file's name there:
//! `coach@own.py`.
//!
//! What is in such a file runs with the user's rights, so nothing of it runs, not even to read what
//! it declares, before the user has said yes to that very text; and none that is allowed runs
//! before Settings shows the choices or a session picks one.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use bytes::Bytes;
use ra_core::classes::files::{File, InUse, PYTHON, PythonConfig, check_name, find};
use ra_core::classes::{
    Chosen, Class, Code, Kind, Mode, Parameter, Part, Stated, There, Values, all, register_file,
    register_parts,
};
use ra_core::page::{Item, Section};
use ra_core::{AgentConfig, Config};
use ra_python::{Declared, DeclaredPart, Interpreter, Source, Team, found, stated_with};
use ra_words::say;
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// The user's Python files, and how they run.
pub(super) struct Files<'a> {
    folder: &'a Path,
    config: &'a PythonConfig,
}

/// A file that waits for the user's yes.
#[derive(Debug, Serialize)]
pub(super) struct Asks {
    file: String,
    /// The SHA-256 of its text: the yes is to this one.
    hash: String,
    /// They said yes to an earlier text of it.
    changed: bool,
}

/// The user's Python files.
#[derive(Default)]
pub(super) struct All {
    /// The classes of those that may run.
    pub ids: Vec<String>,
    pub asks: Vec<Asks>,
    /// The files that may run.
    pub allowed: Vec<String>,
    /// Those that may and cannot be used, each with why.
    pub wrong: Vec<(String, String)>,
}

impl All {
    fn waits(&self, file: &str) -> bool {
        self.asks.iter().any(|ask| ask.file == file)
    }

    /// Whether it is said already why the class `id` is not there.
    pub fn says(&self, id: &str) -> bool {
        let wrong = |file: &str| self.wrong.iter().any(|(one, _)| one == file);
        file_of(id).is_some_and(|file| self.waits(file) || wrong(file))
    }
}

/// What a file declared, or why it could not, when it last ran for that.
struct Known {
    hash: String,
    interpreter: Interpreter,
    source: Source,
    declares: Result<Declares, String>,
}

#[derive(Clone)]
struct Declares {
    classes: Vec<Class>,
    parts: Vec<Part>,
    /// The parts that come with the app, which it knows from the module that brings them.
    ready: Vec<Part>,
}

static KNOWN: Mutex<Option<HashMap<PathBuf, Known>>> = Mutex::new(None);

/// The file that the class or the part of this id is in.
pub(super) fn file_of(class: &str) -> Option<&str> {
    let (_, file) = class.rsplit_once('@')?;
    file.ends_with(PYTHON).then_some(file)
}

/// The files that `value` names a class of, wherever in it, and those that what it holds does.
fn files_in<'a>(value: &'a Value, into: &mut BTreeSet<&'a str>) {
    match value {
        Value::String(name) => into.extend(file_of(name)),
        Value::Array(all) => all.iter().for_each(|one| files_in(one, into)),
        Value::Object(all) => all.values().for_each(|one| files_in(one, into)),
        _ => {}
    }
}

/// The files beside `own` that have a part among its `values`, as they were read: they run in its
/// process.
fn others(own: &Source, values: &Value) -> Vec<Source> {
    let mut files = BTreeSet::new();
    files_in(values, &mut files);
    let known = KNOWN.lock().unwrap();
    let there = files.iter().filter_map(|file| {
        let known = known.as_ref()?.get(&own.path.with_file_name(file))?;
        (known.source.path != own.path).then(|| known.source.clone())
    });
    there.collect()
}

/// Notes in a session which Python files it is made of, those in `folder` as they were read, and
/// writes the text of each into `records`, a folder beside the records, under its hash: a file
/// changed later so does not hide what a run was made with.
pub fn keeps(config: &mut Config, folder: &Path, records: &Path) -> std::io::Result<()> {
    let chosen = config.chosen.iter().flat_map(Chosen::all);
    let named: Vec<_> = chosen.map(|one| json!([one.class, one.params])).collect();
    let mut files = BTreeSet::new();
    named.iter().for_each(|one| files_in(one, &mut files));
    let known = KNOWN.lock().unwrap();
    for file in files {
        let Some(known) = known
            .as_ref()
            .and_then(|known| known.get(&folder.join(file)))
        else {
            continue;
        };
        let text = records.join(format!("{}{PYTHON}", known.hash));
        if !text.exists() {
            std::fs::create_dir_all(records)?;
            std::fs::write(text, &known.source.text)?;
        }
        config.python.insert(file.into(), known.hash.clone());
    }
    Ok(())
}

fn hash(text: &[u8]) -> String {
    let hash = Sha256::digest(text);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl<'a> Files<'a> {
    pub fn of(in_use: &'a InUse, folder: &'a Path) -> Self {
        let config = &in_use.python;
        Self { folder, config }
    }

    /// Of a file in the folder: its name is no way to another one.
    fn read(&self, file: &str) -> Result<(Source, String), String> {
        check_name(file)?;
        let path = self.folder.join(file);
        let text = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let hash = hash(&text);
        let text = Bytes::from(text);
        Ok((Source { path, text }, hash))
    }

    /// An error when the text of `file` is not the one of this hash.
    pub fn is(&self, file: &str, hash: &str) -> Result<(), String> {
        match self.read(file)?.1 == hash {
            true => Ok(()),
            false => Err(say!("own.just_changed", file = file).shown()),
        }
    }

    /// Whether the user said yes to this text, or to another of this file.
    fn asks(&self, file: &str, hash: String) -> Option<Asks> {
        let yes = self.config.allowed.get(file);
        (yes != Some(&hash)).then(|| Asks {
            file: file.into(),
            changed: yes.is_some(),
            hash,
        })
    }

    /// The classes of every file that may run are there after this. One that could not be used is
    /// tried again.
    pub fn all(&self) -> All {
        let files = std::fs::read_dir(self.folder).into_iter().flatten();
        let files = files.filter_map(|entry| entry.ok()?.file_name().into_string().ok());
        let mut files: Vec<_> = files
            .filter(|file| file.ends_with(PYTHON) && !file.starts_with('.'))
            .collect();
        files.sort_by_key(|file| file.to_lowercase());
        let mut found = All::default();
        for file in files {
            let ready = self.read(&file).and_then(|(source, hash)| {
                match self.asks(&file, hash.clone()) {
                    Some(ask) => found.asks.push(ask),
                    None => self.runs(&file, source, hash, true)?,
                }
                Ok(())
            });
            match ready {
                Err(why) => {
                    if self.config.allowed.contains_key(&file) {
                        found.allowed.push(file.clone());
                    }
                    found.wrong.push((file, why));
                }
                Ok(()) if found.waits(&file) => {}
                Ok(()) => {
                    let its = |class: &Class| file_of(&class.id) == Some(&file);
                    let its = all().into_iter().filter(|class| its(class));
                    found.ids.extend(its.map(|class| class.id.clone()));
                    found.allowed.push(file);
                }
            }
        }
        found
    }

    /// A file that ran once and whose yes the user has taken back since is not there any more: a value of
    /// another file's team can name it without being a part ([`others`]).
    fn forgets_what_may_not_run(&self) {
        let may = |path: &Path, known: &Known| {
            let name = path.file_name().and_then(|name| name.to_str());
            path.parent() != Some(self.folder)
                || name.is_some_and(|name| self.config.allowed.get(name) == Some(&known.hash))
        };
        let mut known = KNOWN.lock().unwrap();
        if let Some(known) = known.as_mut() {
            known.retain(|path, known| may(path, known));
        }
    }

    /// The class or the part `name` is there after this, when it is one of a file's.
    pub fn knows(&self, name: &str) -> Result<(), String> {
        let Some(file) = file_of(name) else {
            return Ok(());
        };
        let (source, hash) = self.read(file)?;
        match self.asks(file, hash.clone()) {
            None => self.runs(file, source, hash, false),
            Some(Asks { changed: true, .. }) => Err(say!("own.changed", file = file).shown()),
            Some(_) => Err(say!("own.not_allowed", file = file).shown()),
        }
    }

    /// The classes of the file `name` and of all that do a part in it are there after this. What is
    /// wrong with the files themselves is said by whoever uses them.
    pub fn needs(&self, name: &str, there: &There) -> Result<(), String> {
        let (mut names, mut seen) = (vec![name.to_owned()], HashSet::new());
        while let Some(name) = names.pop() {
            if !seen.insert(name.clone()) {
                continue;
            }
            self.knows(&name)?;
            if let Ok((file, _)) = find(Some(self.folder), &name) {
                self.knows(&file.class)?;
                self.parts(&file)?;
                names.extend(file.others(there));
            }
        }
        Ok(())
    }

    /// The parts that the values of a file pick are there after this, when they are the user's.
    pub fn parts(&self, file: &File) -> Result<(), String> {
        file.parts().iter().try_for_each(|part| self.knows(part))
    }

    /// Runs the file for what it declares, unless it did already: this very text, in the same way.
    fn runs(&self, file: &str, source: Source, hash: String, again: bool) -> Result<(), String> {
        let seconds = |of: f64, what: &str| {
            Duration::try_from_secs_f64(of)
                .map_err(|_| format!("session.team.python.{what} is no time"))
        };
        let interpreter = Interpreter {
            answers_within: seconds(self.config.answers_within_s, "answers_within_s")?,
            starts_within: seconds(self.config.starts_within_s, "starts_within_s")?,
            ..Interpreter::new(&self.config.command, self.folder)
        };
        let mut known = KNOWN.lock().unwrap();
        let known = known.get_or_insert_default();
        let there = known.get(&source.path).filter(|known| {
            let same = known.hash == hash && known.interpreter == interpreter;
            same && !(again && known.declares.is_err())
        });
        let declares = match there {
            Some(known) => known.declares.clone(),
            None => {
                let declares = found(&interpreter, &source).map(|found| {
                    let class = |one| class(one, file, &interpreter, &source);
                    let own = |one| part(one, Some(file));
                    Declares {
                        classes: found.teams.into_iter().map(class).collect(),
                        parts: found.parts.into_iter().map(own).collect(),
                        ready: found.ready.into_iter().map(|one| part(one, None)).collect(),
                    }
                });
                let now = Known {
                    hash,
                    interpreter,
                    source: source.clone(),
                    declares: declares.clone(),
                };
                known.insert(source.path, now);
                declares
            }
        }?;
        // The parts first: a team may name one as a default.
        register_parts(None, declares.ready)
            .and_then(|()| register_parts(Some(file), declares.parts))
            .and_then(|()| register_file(file, declares.classes))
            .map_err(|e| format!("{file}: {e}"))
    }
}

/// The classes that the team in use is made of are there after this, for a session that starts.
pub(super) fn needed(in_use: &InUse) -> Result<(), String> {
    let Some(folder) = in_use.folder.as_deref() else {
        return Ok(());
    };
    let files = Files::of(in_use, folder);
    files.forgets_what_may_not_run();
    match &in_use.name {
        Some(name) => files.needs(name, &in_use.there()),
        None => Ok(()),
    }
}

fn class(one: Declared, file: &str, interpreter: &Interpreter, source: &Source) -> Class {
    let (interpreter, source) = (interpreter.clone(), source.clone());
    let id = format!("{}@{file}", one.id);
    let page = one.page.unwrap_or_else(|| page(&one.params));
    let states = (one.config).then(|| states(&one.id, &interpreter, &source));
    let code = Code::new(move |values, agents| {
        let values = json!(values);
        let others = others(&source, &values);
        let team = Team::start_with(&interpreter, &source, &others, &one.id, &values, agents)?;
        Ok(team.parts())
    });
    let code = match one.thinks {
        true => code.thinking(),
        false => code,
    };
    Class {
        id,
        version: one.version,
        modes: vec![Mode::Normal],
        title: one.title,
        info: one.info,
        params: one.params,
        page,
        lower: |_, _| {},
        code: Some(match states {
            Some(states) => code.stating(states),
            None => code,
        }),
    }
}

fn part(one: DeclaredPart, file: Option<&str>) -> Part {
    let id = file.map_or(one.id.clone(), |file| format!("{}@{file}", one.id));
    let page = one.page.unwrap_or_else(|| page(&one.params));
    Part::new(one.of, &id, one.title, one.info, one.params, page)
}

/// How Settings shows the values of one that does not say: who works, the parts of these, and the
/// team's other values, all together, for they say how these work. One without anybody has its values alone.
fn page(params: &[Parameter]) -> Vec<Section> {
    use Kind::{Count, Enum, Flag, Fraction, Number, Part, Seconds, Text};
    let place = |param: &&Parameter| match param.kind {
        Part => 1,
        Flag | Count | Number | Seconds | Fraction | Enum | Text => 2,
        _ => 0,
    };
    let mut all: Vec<_> = params.iter().collect();
    all.sort_by_key(place);
    let Some(first) = all.first() else {
        return Vec::new();
    };
    let title = match place(first) {
        0 => say!("block.who"),
        1 => say!("class.parts"),
        _ => say!("class.values"),
    };
    let items = all.iter().map(|param| Item::new(&param.name));
    vec![Section::new(title, items)]
}

/// Asks the class `id` what it says of itself, once for the same values: Settings wants to know it
/// each time it shows the choices.
fn states(
    id: &str,
    interpreter: &Interpreter,
    source: &Source,
) -> impl Fn(&Values, &[AgentConfig]) -> Result<Stated, String> + use<> {
    let (id, interpreter, source) = (id.to_owned(), interpreter.clone(), source.clone());
    let known = Mutex::new(HashMap::new());
    move |values, agents| {
        let models: Vec<_> = agents.iter().map(|a| (&a.name, &a.model)).collect();
        let values = json!(values);
        let others = others(&source, &values);
        let texts: Vec<_> = others.iter().map(|other| hash(&other.text)).collect();
        let of = json!([values, models, texts]).to_string();
        let mut known = known.lock().unwrap();
        if let Some(stated) = known.get(&of) {
            return Ok(Stated::clone(stated));
        }
        let stated = stated_with(&interpreter, &source, &others, &id, &values, agents)?;
        known.insert(of, stated.clone());
        Ok(stated)
    }
}
