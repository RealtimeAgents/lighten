//! Where a session's records go: one JSON object a line, and beside them, when asked for, the
//! pictures its actions were decided and judged on. A password typed for the user is not in them
//! ([`Passwords`]). How long the records of earlier sessions stay is [`tidy_records`]'s. The single steps of
//! a policy are not in them: who wants them has them in files of their own (`steps.rs`).

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, SystemTime};

use bytes::Bytes;
use ra_model::{Hides, Passwords};
use ra_protocol::Micros;
use serde_json::{Value, json};

use crate::broke::{self, Broke};

mod by_order;
mod steps;
mod told;

use steps::Steps;
pub(crate) use told::{Of, SAYS_WHOSE, Told};

/// The pictures held for an action still to come take at most this many bytes: at five frames a
/// second, about a minute and a half of them. A reply is decided on the frame it was asked for,
/// however many have come since.
const HELD_PICTURES: usize = 64 << 20;

/// So many frames at most are held while nobody is at work ([`Records::hold`]): the last ten seconds, at five
/// a second. And so many records in all, for whatever else the shell said meanwhile.
const HELD_FRAMES: usize = 50;
const HELD_RECORDS: usize = 500;

/// While it is open whether a typed text is a password, this many records at most are kept to be
/// written once more: some minutes of frames, longer than the user is asked anything.
const OPEN_RECORDS: usize = 5_000;

#[derive(Clone)]
pub struct Records {
    sink: Sink,
    passwords: Passwords,
    forgotten: Forgotten,
    /// Whose the last line was that said it, for one that is written when the session is gone; 0 for none.
    last: Arc<AtomicU64>,
    /// The single steps of policies are kept too.
    steps: bool,
    /// What was seen while nobody was at work, the first first.
    held: Arc<Mutex<VecDeque<Held>>>,
}

/// What nothing may come of, and then is not kept.
enum Held {
    Record(Value),
    /// The picture this frame shows, under this name.
    Picture(u64, String),
}

impl Held {
    fn is_frame(&self) -> bool {
        matches!(self, Self::Record(record) if record["message"]["type"] == "frame")
    }
}

/// The tasks of a session that the user had deleted since ([`forget_task`]), by their numbers: what
/// tells a model of the ones before leaves them out from then on.
#[derive(Clone, Default)]
pub(crate) struct Forgotten(Arc<Mutex<BTreeSet<u64>>>);

impl Forgotten {
    pub(crate) fn has(&self, task: u64) -> bool {
        self.0.lock().expect("no holder panics").contains(&task)
    }

    fn add(&self, task: u64) {
        self.0.lock().expect("no holder panics").insert(task);
    }
}

#[derive(Clone)]
enum Sink {
    None,
    Memory(Arc<Mutex<Vec<Value>>>),
    /// With whether pictures are kept.
    File(Arc<Sender<Job>>, bool),
}

enum Job {
    Line(Value),
    /// The steps of policies are kept too, all sessions' in at most so many million bytes.
    KeepSteps(u32),
    /// What a policy's engine did.
    Step(Value),
    /// The picture that came with this frame.
    Picture(u64, Bytes),
    /// Keep the picture this frame shows, as `NAME-frame-ID.jpg`.
    Keep(u64, String),
    /// It is known of a typed text whether it was a password.
    Settled,
    /// The user wants nothing kept of a task that is over; answered when that is so, with the lines there were.
    Forget(u64, Sender<std::io::Result<String>>),
    /// Nor of any that is over; answered with their numbers too.
    ForgetAll(Sender<std::io::Result<(Vec<u64>, String)>>),
    /// Answers when everything before it is on disk.
    Flush(Sender<()>),
}

/// The last pictures that came, for [`Job::Keep`].
#[derive(Default)]
struct Pictures {
    held: VecDeque<(u64, Bytes)>,
    bytes: usize,
}

impl Pictures {
    fn hold(&mut self, frame: u64, jpeg: Bytes) {
        self.bytes += jpeg.len();
        self.held.push_back((frame, jpeg));
        while self.bytes > HELD_PICTURES {
            let (_, oldest) = self.held.pop_front().expect("its bytes are counted");
            self.bytes -= oldest.len();
        }
    }

    /// What `frame` shows: its own picture, or for a heartbeat the last one before it.
    fn shown_by(&self, frame: u64) -> Option<&Bytes> {
        let newest = self.held.iter().rev().find(|(id, _)| *id <= frame);
        newest.map(|(_, jpeg)| jpeg)
    }
}

/// A file that a session of this process writes now, with who writes it: what is to go from such a file,
/// only that one can take out.
struct Written {
    log: PathBuf,
    writer: Weak<Sender<Job>>,
    forgotten: Forgotten,
}

static WRITTEN: Mutex<Vec<Written>> = Mutex::new(Vec::new());

/// The records' file, being written.
struct Log {
    path: PathBuf,
    out: BufWriter<File>,
    passwords: Passwords,
    /// How many passwords there had been when it was last searched for them ([`Hides::ever`]).
    hidden: usize,
    /// While it is open whether a text is a password: where in the file the first record begins
    /// that was written since, and all since, whole.
    open: Option<(u64, Vec<Value>)>,
}

impl Log {
    /// Opens the file at `path` to write at its end.
    fn file(path: &Path) -> std::io::Result<File> {
        let log = File::options().create(true).append(true).open(path)?;
        // Held while the file is open: another session's [`tidy_records`], of this process or
        // of any other, leaves it. On Windows a lock would keep History from reading it too, and
        // whether a file is open anywhere can be asked for ([`being_written`]).
        #[cfg(not(windows))]
        let _ = log.try_lock();
        Ok(log)
    }

    fn line(&mut self, record: Value) -> std::io::Result<()> {
        let now = self.passwords.now();
        if now.as_ref().is_some_and(|now| now.open) {
            if self.open.is_none() {
                self.out.flush()?;
                let from = self.out.get_ref().metadata()?.len();
                self.open = Some((from, Vec::new()));
            }
            // Too many to keep: what is hidden in them stays so.
            self.open.take_if(|(_, since)| since.len() >= OPEN_RECORDS);
        }
        writeln!(self.out, "{}", told(&record, now.as_deref()))?;
        if let Some((_, since)) = &mut self.open {
            since.push(record);
        }
        Ok(())
    }

    /// Writes the file again where something in it is to be hidden now, or shown, that was not:
    /// into another beside it, which then takes its place, so that nothing is lost half way.
    fn again(&mut self) -> std::io::Result<()> {
        self.out.flush()?;
        let mut old = File::open(&self.path)?;
        let (mut from, since) = match self.open.take() {
            Some(open) => open,
            None => (old.metadata()?.len(), Vec::new()),
        };
        let now = self.passwords.now();
        let now = now.as_deref();
        // In what was written before, only a password that is new to it is to be hidden.
        let new = now.filter(|now| now.ever > self.hidden);
        let has_new = |line: Vec<u8>, new: &Hides| new.are_in(&String::from_utf8_lossy(&line));
        let new = new.filter(|new| lines(&old, from).any(|line| has_new(line, new)));
        let since_told: String = (since.iter())
            .map(|record| format!("{}\n", told(record, now)))
            .collect();
        let mut written = String::new();
        old.seek(SeekFrom::Start(from))?;
        old.read_to_string(&mut written)?;
        if new.is_some() || written != since_told {
            let (anew, file) = Anew::beside(&self.path)?;
            let mut out = BufWriter::new(file);
            match new {
                None => {
                    old.rewind()?;
                    std::io::copy(&mut (&old).take(from), &mut out)?;
                }
                Some(new) => {
                    for line in lines(&old, from) {
                        let text = String::from_utf8_lossy(&line);
                        match serde_json::from_str(&text) {
                            Ok(record) if new.are_in(&text) => {
                                writeln!(out, "{}", told(&record, Some(new)))?;
                            }
                            _ => out.write_all(&line)?,
                        }
                    }
                }
            }
            out.flush()?;
            from = out.get_ref().metadata()?.len();
            out.write_all(since_told.as_bytes())?;
            out.flush()?;
            // Closed first: Windows does not replace a file that is open here.
            drop(old);
            self.out = out;
            if let Err(why) = anew.replaces() {
                // Another program has it open there and lets nobody replace it.
                self.out = BufWriter::new(Self::file(&self.path)?);
                return Err(why);
            }
        }
        self.hidden = now.map_or(self.hidden, |now| now.ever);
        self.open = now.filter(|now| now.open).map(|_| (from, since));
        Ok(())
    }

    /// Takes the task out of what is written, and its pictures out of `frames`. Returns its lines.
    fn forget(&mut self, task: u64, frames: Option<&Path>) -> std::io::Result<String> {
        self.out.flush()?;
        let text = std::fs::read_to_string(&self.path)?;
        let told = Told::read(&text);
        if told.under_way() == Some(task) {
            // What it writes next would be of no task.
            return Err(std::io::ErrorKind::ResourceBusy.into());
        }
        match told.lines_with(|of| of == task) {
            gone if gone.is_empty() => Ok(String::new()),
            gone => self.cut(&text, &gone, frames),
        }
    }

    /// The same for every task that is over, with their numbers.
    fn forget_all(&mut self, frames: Option<&Path>) -> std::io::Result<(Vec<u64>, String)> {
        self.out.flush()?;
        let text = std::fs::read_to_string(&self.path)?;
        let told = Told::read(&text);
        let under_way = told.under_way();
        let gone = self.cut(&text, &told.lines_with(|of| Some(of) != under_way), frames)?;
        let over = told.begun.iter().filter(|of| Some(**of) != under_way);
        Ok((over.copied().collect(), gone))
    }

    /// Writes the file, whose text is `text`, again without the lines `gone`, and returns those.
    fn cut(
        &mut self,
        text: &str,
        gone: &[Range<usize>],
        frames: Option<&Path>,
    ) -> std::io::Result<String> {
        let left = without(text, gone);
        let (anew, file) = Anew::beside(&self.path)?;
        let mut out = BufWriter::new(file);
        out.write_all(left.as_bytes())?;
        out.flush()?;
        self.out = out;
        if let Err(why) = anew.replaces() {
            self.out = BufWriter::new(Self::file(&self.path)?);
            return Err(why);
        }
        // What is kept to be written once more is a record for each line from there on: those of the lines
        // that went go too.
        if let Some((from, since)) = &mut self.open {
            let mut at = *from as usize;
            let mut lines = text[at..].split_inclusive('\n');
            since.retain(|_| {
                let here = at;
                at += lines.next().map_or(0, str::len);
                !gone.iter().any(|gone| gone.contains(&here))
            });
            let before = gone.iter().filter(|gone| gone.end <= *from as usize);
            *from -= before.map(|gone| gone.len() as u64).sum::<u64>();
        }
        without_pictures(text, gone, frames);
        Ok(gone.iter().map(|gone| &text[gone.clone()]).collect())
    }
}

/// The records written anew beside `log`, to take its place: in a file of its own each time, so that nothing
/// an earlier try left is in it. It is gone again unless it got there.
struct Anew {
    path: PathBuf,
    log: PathBuf,
    there: bool,
}

impl Anew {
    fn beside(log: &Path) -> std::io::Result<(Self, File)> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let one = NEXT.fetch_add(1, Ordering::Relaxed);
            let mut path = log.as_os_str().to_owned();
            path.push(format!(".{}-{one}.new", std::process::id()));
            let path = PathBuf::from(path);
            match File::options().create_new(true).append(true).open(&path) {
                Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => {}
                file => {
                    let file = file?;
                    // As [`Log::file`]: it is the session's file from now on.
                    #[cfg(not(windows))]
                    let _ = file.try_lock();
                    let anew = Self {
                        path,
                        log: log.to_path_buf(),
                        there: false,
                    };
                    return Ok((anew, file));
                }
            }
        }
    }

    fn replaces(mut self) -> std::io::Result<()> {
        std::fs::rename(&self.path, &self.log)?;
        self.there = true;
        Ok(())
    }
}

impl Drop for Anew {
    fn drop(&mut self) {
        if !self.there {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// The session a file is of that was left where the app came to its end while it wrote its records anew
/// ([`Anew`]).
fn left_of(name: &str) -> Option<&str> {
    let (session, _) = name.strip_suffix(".new")?.split_once(".jsonl")?;
    Some(session).filter(|session| is_session(session))
}

/// `text` without the parts `gone`, which are in their order.
fn without(text: &str, gone: &[Range<usize>]) -> String {
    let mut left = String::new();
    let mut from = 0;
    for gone in gone {
        left.push_str(&text[from..gone.start]);
        from = gone.end;
    }
    left + &text[from..]
}

/// Removes the pictures kept for the actions in the lines `gone` of these records, and of the apps left, those
/// whose frame the other lines do not have.
fn without_pictures(records: &str, gone: &[Range<usize>], frames: Option<&Path>) {
    let Some(frames) = frames else { return };
    let read = |line: &str| serde_json::from_str::<Value>(line).unwrap_or_default();
    let lines = gone.iter().flat_map(|gone| records[gone.clone()].lines());
    let act = |line: &str| {
        let record = read(line);
        let id = record["action_id"].as_str();
        let id = id.filter(|_| record["kind"] == "action")?;
        Some(format!("{id}-"))
    };
    let acts: Vec<String> = lines.filter_map(act).collect();
    let left = without(records, gone);
    let shown = left.lines().filter(|line| line.contains("\"frame_id\""));
    let shown: BTreeSet<u64> = shown
        .filter_map(|line| read(line)["message"]["frame_id"].as_u64())
        .collect();
    for path in files(frames, is_picture).0 {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let app = name.strip_prefix(APP_LEFT);
        let frame = app.and_then(|name| name.strip_prefix("-frame-")?.parse().ok());
        if match frame {
            Some(frame) => !shown.contains(&frame),
            None => acts.iter().any(|act| name.starts_with(act.as_str())),
        } {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// The file with the summary of these records' tasks (`past/summary.rs`), which has the tasks' words too: it
/// goes with any of them, and with the records.
pub(crate) fn summary_of(log: &Path) -> Option<PathBuf> {
    folder_of(log, SUMMARY)
}

const SUMMARY: &str = "tasks.json";

/// The session that a summary is of, by the summary's name.
fn summarized(name: &str) -> Option<&str> {
    let session = name.strip_suffix(SUMMARY)?.strip_suffix('-')?;
    Some(session).filter(|session| is_session(session))
}

/// Who writes `log`, where a session of this process does.
fn writer_of(log: &Path) -> Option<(Arc<Sender<Job>>, Forgotten)> {
    let written = WRITTEN.lock().expect("no holder panics");
    let of_it = written.iter().find(|written| written.log == log)?;
    Some((of_it.writer.upgrade()?, of_it.forgotten.clone()))
}

/// The folder beside `log` with what else is kept of its session, its `frames` for one; or the file.
fn folder_of(log: &Path, what: &str) -> Option<PathBuf> {
    let log = log.to_string_lossy();
    let name = log.strip_suffix(".jsonl")?;
    Some(format!("{name}-{what}").into())
}

/// Removes all that the records in `log` have of `task`, which is over, and what is beside them of it: a
/// session's that is over, or of one that this process writes now, whose models are told of the task no
/// more. One that is under way, or that another process writes, is refused as busy.
pub fn forget_task(log: &Path, task: u64) -> std::io::Result<()> {
    let beside_gone = || {
        for file in [given(log, task), summary_of(log)].into_iter().flatten() {
            let _ = std::fs::remove_file(file);
        }
    };
    if let Some((writer, forgotten)) = writer_of(log) {
        let (done, wait) = channel();
        if writer.send(Job::Forget(task, done)).is_ok()
            && let Ok(done) = wait.recv()
        {
            let gone = done?;
            forgotten.add(task);
            beside_gone();
            return not_remembered_from(&gone);
        }
    }
    // One after the other: each writes the whole file, from what it read.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    if is_being_written(log) {
        return Err(std::io::ErrorKind::ResourceBusy.into());
    }
    let text = std::fs::read_to_string(log)?;
    let gone = Told::read(&text).lines_with(|of| of == task);
    if gone.is_empty() {
        beside_gone();
        return Ok(());
    }
    let (anew, mut file) = Anew::beside(log)?;
    file.write_all(without(&text, &gone).as_bytes())?;
    // When the session was keeps how long its other tasks are kept.
    file.set_modified(std::fs::metadata(log).and_then(|meta| meta.modified())?)?;
    // Closed first: Windows does not replace a file, nor by one, that is open here.
    drop(file);
    anew.replaces()?;
    beside_gone();
    without_pictures(&text, &gone, folder_of(log, "frames").as_deref());
    let gone: String = gone.into_iter().map(|gone| &text[gone]).collect();
    steps::forget(log, &gone);
    not_remembered_from(&gone)
}

/// What the user had remembered in the tasks of these lines, which are deleted, says no more that it is
/// from there.
fn not_remembered_from(gone: &str) -> std::io::Result<()> {
    crate::memory::tasks_deleted(gone).map_err(|why| std::io::Error::other(String::from(why)))
}

/// Writes a table of tasks into a file of its own in `dir`, for the user to open where they like.
pub fn write_table(dir: &Path, table: &str) -> std::io::Result<PathBuf> {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let now = now.map_or(0, |now| now.as_secs());
    let file = dir.join(format!("{TABLE}{now}.csv"));
    std::fs::write(&file, table)?;
    Ok(file)
}

const TABLE: &str = "tasks-";

fn is_table(name: &str) -> bool {
    let time = name.strip_prefix(TABLE);
    time.and_then(|name| name.strip_suffix(".csv"))
        .is_some_and(digits)
}

/// Removes the records of all the sessions in `dir`, with what is beside them, and the tables made of them.
/// Of one that this process writes now the task under way stays; one that another process writes stays whole.
pub fn forget_tasks(dir: &Path) -> std::io::Result<()> {
    for table in files(dir, is_table).0 {
        std::fs::remove_file(table)?;
    }
    for session in sessions(dir) {
        if let Some((writer, forgotten)) = writer_of(&session.log) {
            let (done, wait) = channel();
            if writer.send(Job::ForgetAll(done)).is_ok()
                && let Ok(tasks) = wait.recv()
            {
                let (tasks, gone) = tasks?;
                for task in tasks {
                    forgotten.add(task);
                    if let Some(given) = given(&session.log, task) {
                        let _ = std::fs::remove_file(given);
                    }
                }
                not_remembered_from(&gone)?;
                continue;
            }
        }
        if !being_written(&session.log) {
            // One that does not read has no lines to go by.
            let gone = std::fs::read_to_string(&session.log).unwrap_or_default();
            session.remove()?;
            not_remembered_from(&gone)?;
        }
    }
    Ok(())
}

/// What the records in `log` have of `task`, as they stand there, for somebody who is to find out what went
/// wrong: and before it who worked, on what system, and what Live's model was told as its session was
/// opened, where it had a part in it. No pictures. The words and names in `hide`, with commas
/// between, are blacked out in all of it.
pub fn task_records(log: &Path, task: u64, hide: &str) -> std::io::Result<String> {
    if let Some((writer, _)) = writer_of(log) {
        let (done, wait) = channel();
        if writer.send(Job::Flush(done)).is_ok() {
            let _ = wait.recv();
        }
    }
    let text = std::fs::read_to_string(log)?;
    let read = Told::read(&text);
    let lines = read.lines_of(|of| of == task);
    if lines.is_empty() {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    let first = read.lines.iter().find(|line| line.of.is_some());
    let first = first.map_or(0, |line| line.at.start);
    let who = |line: &&str| {
        let record: Value = serde_json::from_str(line).unwrap_or_default();
        record["kind"] == "run" || record["message"]["type"] == "hello"
    };
    let mut told: String = text[..first].split_inclusive('\n').filter(who).collect();
    told.extend(live_was_told(&text, &read, &lines));
    for lines in lines {
        told.extend(text[lines].split_inclusive('\n').map(without_place));
    }
    let hide: Vec<Vec<char>> = (hide.split([',', '，', '、', ';', '；', '\n']))
        .map(|word| small(word.trim()))
        .filter(|word| !word.is_empty())
        .collect();
    Ok(match hide.is_empty() {
        true => told,
        false => without_words(&told, &hide),
    })
}

/// The lines of `text` that say what Live's model was told as its session was opened, as far as it held for
/// the task of these `lines`; none for one that Live had no part in.
fn live_was_told<'a>(text: &'a str, read: &Told, lines: &[Range<usize>]) -> Vec<&'a str> {
    let has = |at: &Range<usize>, what: &str| text[at.clone()].contains(what);
    let its = lines.iter().any(|at| has(at, "\"kind\":\"live\""));
    let (Some(first), Some(last)) = (lines.first(), lines.last().filter(|_| its)) else {
        return Vec::new();
    };
    let opened = read.lines.iter().map(|line| &line.at);
    let opened = opened.take_while(|at| at.end <= last.end);
    let mut opened: Vec<_> = opened
        .filter(|at| has(at, "\"event\":\"opens\"") && has(at, "\"told\":{"))
        .collect();
    // The one it began with, and those that took its place while it went on.
    if let Some(began) = opened.iter().rposition(|at| at.end <= first.start) {
        opened.drain(..began);
    }
    opened.into_iter().map(|at| &text[at.clone()]).collect()
}

/// A line without where the user's memory is on their computer, which only [`not_remembered_from`] is to know.
fn without_place(line: &str) -> Cow<'_, str> {
    let mut record: Value = match line.contains("\"memory\"") && line.contains("\"file\"") {
        true => serde_json::from_str(line).unwrap_or_default(),
        false => return line.into(),
    };
    match record["kind"] == "memory" && record["file"].take() != Value::Null {
        true => format!("{record}\n").into(),
        false => line.into(),
    }
}

/// Letter by letter, small: a word is hidden however it is written.
fn small(text: &str) -> Vec<char> {
    let small = |letter: char| letter.to_lowercase().next().unwrap_or(letter);
    text.chars().map(small).collect()
}

/// What stands in the place of a hidden word, the same for each: its length would say something.
const BLACK: &str = "███";

fn blacked(text: &str, hide: &[Vec<char>]) -> String {
    let small = small(text);
    let mut left = String::new();
    let mut letters = text.chars();
    let mut at = 0;
    while at < small.len() {
        let hidden = hide.iter().filter(|word| small[at..].starts_with(word));
        let long = hidden.map(Vec::len).max();
        let next = letters.by_ref().take(long.unwrap_or(1));
        match long {
            Some(_) => {
                next.for_each(drop);
                left.push_str(BLACK);
            }
            None => left.extend(next),
        }
        at += long.unwrap_or(1);
    }
    left
}

/// `records` with `hide` blacked out in all their texts. A text that was written down in pieces, as it was
/// typed or said, is put together at its first: a name may be cut in two there.
fn without_words(records: &str, hide: &[Vec<char>]) -> String {
    let mut lines: Vec<Result<Value, &str>> = (records.lines())
        .map(|line| serde_json::from_str(line).map_err(|_| line))
        .collect();
    // Where the texts begin, by what they are of.
    let mut begun: HashMap<String, usize> = HashMap::new();
    for k in 0..lines.len() {
        let Ok(record) = &mut lines[k] else { continue };
        let message = &mut record["message"];
        let (of, text, more) = match message["type"].as_str() {
            Some("act") => ("/action_id", "/action/text", false),
            Some("type.more") => ("/action_id", "/text", true),
            Some("show") => ("/text/id", "/text/text", message["text"]["append"] == true),
            _ => continue,
        };
        let of = message.pointer(of).and_then(Value::as_str);
        let Some(of) = of.map(str::to_string) else {
            continue;
        };
        let Some(piece) = message.pointer_mut(text).filter(|text| text.is_string()) else {
            continue;
        };
        let Some(&first) = begun.get(&of).filter(|_| more) else {
            begun.insert(of, k);
            continue;
        };
        let piece = std::mem::replace(piece, "".into());
        let Ok(record) = &mut lines[first] else {
            continue;
        };
        let message = &mut record["message"];
        let whole = match message["type"] == "act" {
            true => &mut message["action"]["text"],
            false => &mut message["text"]["text"],
        };
        let both = [whole.as_str(), piece.as_str()].map(Option::unwrap_or_default);
        *whole = both.concat().into();
    }
    let black = |line: Result<Value, &str>| match line {
        Err(line) => blacked(line, hide) + "\n",
        Ok(mut record) => {
            black_out(&mut record, hide);
            format!("{record}\n")
        }
    };
    lines.into_iter().map(black).collect()
}

fn black_out(value: &mut Value, hide: &[Vec<char>]) {
    match value {
        Value::String(text) => *text = blacked(text, hide),
        Value::Array(all) => all.iter_mut().for_each(|one| black_out(one, hide)),
        Value::Object(all) => all.values_mut().for_each(|one| black_out(one, hide)),
        _ => {}
    }
}

/// Writes that into a file of its own, beside the records, for the user to give away: it goes with them.
pub fn give_task(log: &Path, task: u64, hide: &str) -> std::io::Result<PathBuf> {
    let text = task_records(log, task, hide)?;
    let file = given(log, task).ok_or(std::io::ErrorKind::NotFound)?;
    std::fs::create_dir_all(file.parent().expect("it is in the session's folder"))?;
    std::fs::write(&file, text)?;
    Ok(file)
}

/// How the files that [`give_task`] writes begin.
const GIVEN: &str = "lighten-";

fn is_given(name: &str) -> bool {
    name.starts_with(GIVEN) && name.ends_with(".txt")
}

fn given(log: &Path, task: u64) -> Option<PathBuf> {
    let session = log.file_stem()?.to_string_lossy();
    let time = session.strip_prefix("session-")?;
    Some(folder_of(log, "given")?.join(format!("{GIVEN}{time}-task-{task}.txt")))
}

/// A record as it may stand in the file.
fn told<'a>(record: &'a Value, now: Option<&Hides>) -> Cow<'a, Value> {
    match now {
        None => Cow::Borrowed(record),
        Some(hides) => {
            let mut record = record.clone();
            hides.record(&mut record);
            Cow::Owned(record)
        }
    }
}

/// The lines in the first `length` bytes of `file`, each with its end.
fn lines(mut file: &File, length: u64) -> impl Iterator<Item = Vec<u8>> {
    let begins = file.rewind();
    let mut read = BufReader::new(file.take(length));
    std::iter::from_fn(move || {
        let mut line = Vec::new();
        let more = begins.is_ok() && read.read_until(b'\n', &mut line).ok()? > 0;
        more.then_some(line)
    })
}

impl Records {
    fn new(sink: Sink) -> Self {
        Self {
            sink,
            passwords: Passwords::default(),
            forgotten: Forgotten::default(),
            last: Arc::default(),
            steps: false,
            held: Arc::default(),
        }
    }

    /// Keeps nothing.
    pub fn none() -> Self {
        Self::new(Sink::None)
    }

    /// Keeps the records in memory, as they are; the second value reads them.
    pub fn memory() -> (Self, Arc<Mutex<Vec<Value>>>) {
        let lines = Arc::new(Mutex::new(Vec::new()));
        (Self::new(Sink::Memory(lines.clone())), lines)
    }

    /// Appends to `log`. With `frames`, the picture each action was decided on and the one its
    /// result was judged on are written into that directory, as `a7-decided-frame-120.jpg` and
    /// `a7-judged-frame-124.jpg`, and the last one of each app that was left as
    /// `app-left-frame-130.jpg`. A thread of its own writes, so the session never waits for the
    /// disk.
    pub fn file(log: &Path, frames: Option<PathBuf>) -> std::io::Result<Self> {
        let passwords = Passwords::default();
        let mut log = Log {
            path: log.to_path_buf(),
            out: BufWriter::new(Log::file(log)?),
            passwords: passwords.clone(),
            hidden: 0,
            open: None,
        };
        if let Some(dir) = &frames {
            std::fs::create_dir_all(dir)?;
        }
        let keeps_frames = frames.is_some();
        let (jobs, queue) = channel();
        let mut written = WRITTEN.lock().expect("no holder panics");
        written.retain(|written| written.writer.strong_count() > 0);
        let jobs = Arc::new(jobs);
        let forgotten = Forgotten::default();
        written.push(Written {
            log: log.path.clone(),
            writer: Arc::downgrade(&jobs),
            forgotten: forgotten.clone(),
        });
        drop(written);
        std::thread::spawn(broke::heard(move || {
            let mut pictures = Pictures::default();
            let mut steps: Option<Steps> = None;
            let mut next = queue.recv().ok();
            while let Some(job) = next {
                // A record that cannot be written is lost; the session goes on.
                match job {
                    Job::Line(value) => {
                        let _ = log.line(value);
                    }
                    Job::KeepSteps(max_mb) => {
                        steps = Some(Steps::new(&log.path, max_mb, log.passwords.clone()));
                    }
                    Job::Step(value) => {
                        if let Some(steps) = &mut steps {
                            steps.add(value);
                        }
                    }
                    Job::Settled => {
                        let _ = log.again();
                        if let Some(steps) = &mut steps {
                            steps.settled();
                        }
                        log.passwords.calls_again();
                    }
                    Job::Forget(task, done) => {
                        let gone = log.forget(task, frames.as_deref());
                        if let (Some(steps), Ok(gone)) = (&mut steps, &gone) {
                            steps.forget(gone);
                        }
                        let _ = done.send(gone);
                    }
                    Job::ForgetAll(done) => {
                        let gone = log.forget_all(frames.as_deref());
                        if let (Some(steps), Ok((_, gone))) = (&mut steps, &gone) {
                            steps.forget(gone);
                        }
                        let _ = done.send(gone);
                    }
                    Job::Picture(frame, jpeg) => pictures.hold(frame, jpeg),
                    Job::Keep(frame, name) => {
                        if let (Some(dir), Some(jpeg)) = (&frames, pictures.shown_by(frame)) {
                            let _ =
                                std::fs::write(dir.join(format!("{name}-frame-{frame}.jpg")), jpeg);
                        }
                    }
                    Job::Flush(done) => {
                        let _ = log.out.flush();
                        if let Some(steps) = &mut steps {
                            steps.flush();
                        }
                        let _ = done.send(());
                    }
                }
                // Nothing more for now, and it may be long until there is: what was written is in the file.
                next = queue.try_recv().ok().or_else(|| {
                    let _ = log.out.flush();
                    queue.recv().ok()
                });
            }
        }));
        Ok(Self {
            passwords,
            forgotten,
            ..Self::new(Sink::File(jobs, keeps_frames))
        })
    }

    /// Keeps all that a policy was given and did at each of its steps too, to be replayed, in files of
    /// their own beside `log`. Those in its folder, of all sessions, take at most `max_mb` million bytes
    /// together, 0 for no limit: past that the oldest of them go.
    pub fn with_policy_steps(mut self, max_mb: u32) -> Self {
        self.steps = true;
        if let Sink::File(jobs, _) = &self.sink {
            let _ = jobs.send(Job::KeepSteps(max_mb));
        }
        self
    }

    pub(crate) fn forgotten(&self) -> &Forgotten {
        &self.forgotten
    }

    /// The passwords typed in the session, for whatever else writes a file of it.
    pub fn passwords(&self) -> &Passwords {
        &self.passwords
    }

    /// A typed text went where the shell says ([`Passwords::settled`]).
    pub fn settled(&self, text: &str, passwords: Option<&[[u32; 2]]>) {
        if self.passwords.settled(text, passwords) {
            self.write_again();
        }
    }

    fn write_again(&self) {
        if let Sink::File(jobs, _) = &self.sink {
            let _ = jobs.send(Job::Settled);
        }
    }

    /// A record of a time in which nobody is at work. It is written with the next that is written at all, when
    /// somebody is, if it is one of the last then; else never: what only stands there while the user does
    /// something themselves is nobody's business.
    pub(crate) fn hold(&self, value: Value) {
        self.holds(Held::Record(value));
    }

    /// The same of what frame `frame` showed ([`Records::keep`]).
    pub(crate) fn hold_picture(&self, frame: u64, name: String) {
        self.holds(Held::Picture(frame, name));
    }

    fn holds(&self, one: Held) {
        let mut held = self.held.lock().expect("no holder panics");
        held.push_back(one);
        let is_more = held.iter().filter(|one| one.is_frame()).count() > HELD_FRAMES;
        let oldest = match held.iter().position(Held::is_frame).filter(|_| is_more) {
            None if held.len() > HELD_RECORDS => Some(0),
            frame => frame,
        };
        if let Some(oldest) = oldest {
            held.remove(oldest);
        }
    }

    pub(crate) fn write(&self, value: Value) {
        let held = std::mem::take(&mut *self.held.lock().expect("no holder panics"));
        for one in held {
            match one {
                Held::Record(record) => self.put(record),
                Held::Picture(frame, name) => self.keep(frame, name),
            }
        }
        self.put(value);
    }

    fn put(&self, value: Value) {
        if let Some(of) = value["whose"].as_u64() {
            self.last.store(of, Ordering::Relaxed);
        }
        match &self.sink {
            Sink::None => {}
            Sink::Memory(lines) => lines.lock().expect("no writer panics").push(value),
            Sink::File(jobs, _) => {
                let _ = jobs.send(Job::Line(value));
            }
        }
    }

    /// What a policy's engine did, a step or what it goes on from, for those who keep that.
    pub(crate) fn step(&self, value: &Value) {
        match &self.sink {
            Sink::File(jobs, _) if self.steps => {
                let _ = jobs.send(Job::Step(value.clone()));
            }
            // They are among the records there, which have the rest.
            Sink::Memory(lines) if self.steps && value["event"] == "step" => {
                lines.lock().expect("no writer panics").push(value.clone());
            }
            _ => {}
        }
    }

    /// A picture that came with frame `frame`, which an action may turn out to need.
    pub(crate) fn picture(&self, frame: u64, jpeg: &Bytes) {
        if let Sink::File(jobs, true) = &self.sink {
            let _ = jobs.send(Job::Picture(frame, jpeg.clone()));
        }
    }

    /// Keeps what frame `frame` showed, under `name`.
    pub(crate) fn keep(&self, frame: u64, name: String) {
        if let Sink::File(jobs, true) = &self.sink {
            let _ = jobs.send(Job::Keep(frame, name));
        }
    }

    /// Something of the program's own broke the session, on the shell's clock: for whoever looks for
    /// the cause.
    pub fn broke(&self, broke: &Broke, at_us: Micros) {
        let Broke { message, place } = broke;
        let of = Some(self.last.load(Ordering::Relaxed)).filter(|of| *of > 0);
        let mut record =
            json!({"kind": "broke", "message": message, "place": place, "shell_us": at_us});
        Of {
            whose: of,
            ..Of::default()
        }
        .put(&mut record);
        self.write(record);
    }

    /// Nothing more is heard of the texts that are open ([`Passwords::over`]).
    pub(crate) fn none_open(&self) {
        if self.passwords.over() {
            self.write_again();
        }
    }

    /// Nothing more is written: returns when everything is on disk.
    pub(crate) fn end(&self) {
        self.none_open();
        if let Sink::File(jobs, _) = &self.sink {
            let (done, wait) = channel();
            if jobs.send(Job::Flush(done)).is_ok() {
                let _ = wait.recv();
            }
        }
    }
}

/// All that is kept of one earlier session.
struct Kept {
    log: PathBuf,
    /// The files beside its records, such as pictures, each kind with its directory.
    beside: Vec<(PathBuf, Vec<PathBuf>)>,
    /// How many bytes all that takes, but for a policy's steps.
    bytes: u64,
    /// When something was last written to its records.
    written: SystemTime,
}

/// Whether `name` is one a session of the app's takes: `session-TIME`, TIME in seconds since
/// 1970, or `session-TIME-2` and on.
fn is_session(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("session-") else {
        return false;
    };
    let (time, more) = match rest.split_once('-') {
        Some((time, more)) => (time, Some(more)),
        None => (rest, None),
    };
    time.len() == 10 && digits(time) && more.is_none_or(|n| digits(n) && !n.starts_with('0'))
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// The name under which the last picture of an app that was left is kept.
pub(crate) const APP_LEFT: &str = "app-left";

/// Whether [`Records::file`] writes a picture under this name.
fn is_picture(name: &str) -> bool {
    let parts = name
        .strip_suffix(".jpg")
        .and_then(|name| name.rsplit_once("-frame-"));
    parts.is_some_and(|(of, frame)| {
        digits(frame) && (of == APP_LEFT || of.ends_with("-decided") || of.ends_with("-judged"))
    })
}

/// Whether a model's calls are kept under names like this one ([`ra_model::Archive`]).
fn is_request(name: &str) -> bool {
    let parts = name
        .strip_suffix(".new")
        .unwrap_or(name)
        .strip_suffix(".json")
        .and_then(|name| name.split_once('-'));
    parts.is_some_and(|(number, _)| number.len() >= 6 && digits(number))
}

/// The files in `dir` that `made` knows the names of, and their size together.
fn files(dir: &Path, made: fn(&str) -> bool) -> (Vec<PathBuf>, u64) {
    let mut paths = Vec::new();
    let mut bytes = 0;
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let meta = entry.metadata().ok().filter(|meta| meta.is_file());
        if let Some(meta) = meta.filter(|_| made(&entry.file_name().to_string_lossy())) {
            paths.push(entry.path());
            bytes += meta.len();
        }
    }
    (paths, bytes)
}

/// Whether a session writes these records now, or whether they cannot be written at all.
fn being_written(log: &Path) -> bool {
    held(log).unwrap_or(true)
}

/// Whether a session writes these records now, of this process or, as a browser job does, of another.
pub fn is_being_written(log: &Path) -> bool {
    held(log) == Some(true)
}

/// Whether somebody has the records open to write them; none when that cannot be told.
fn held(log: &Path) -> Option<bool> {
    let mut options = File::options();
    options.append(true);
    // Shared with nobody: it does not open while another has it open.
    #[cfg(windows)]
    {
        const SHARING_VIOLATION: i32 = 32;
        std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 0);
        match options.open(log) {
            Ok(_) => Some(false),
            Err(why) => (why.raw_os_error() == Some(SHARING_VIOLATION)).then_some(true),
        }
    }
    // The session that writes it holds the lock ([`Records::file`]).
    #[cfg(not(windows))]
    match options.open(log).ok()?.try_lock() {
        Ok(()) => Some(false),
        Err(std::fs::TryLockError::WouldBlock) => Some(true),
        Err(std::fs::TryLockError::Error(_)) => None,
    }
}

/// The sessions in `dir`, by their names: whatever else lies there is not the app's.
fn sessions(dir: &Path) -> Vec<Kept> {
    let mut sessions = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(session) = left_of(&name)
            && !being_written(&dir.join(format!("{session}.jsonl")))
            && !is_being_written(&entry.path())
        {
            let _ = std::fs::remove_file(entry.path());
        }
        // Its records were taken away by somebody.
        if summarized(&name).is_some_and(|it| !dir.join(format!("{it}.jsonl")).exists()) {
            let _ = std::fs::remove_file(entry.path());
        }
        let session = name.strip_suffix(".jsonl").filter(|name| is_session(name));
        let meta = entry.metadata().ok().filter(|meta| meta.is_file());
        let (Some(session), Some(meta)) = (session, meta) else {
            continue;
        };
        let Ok(written) = meta.modified() else {
            continue;
        };
        let mut bytes = meta.len();
        let mut beside = |what: &str, made| {
            let dir = dir.join(format!("{session}-{what}"));
            let (paths, more) = files(&dir, made);
            bytes += more;
            (dir, paths)
        };
        let mut beside = vec![
            beside("frames", is_picture),
            beside("requests", is_request),
            beside("given", is_given),
        ];
        // They have a limit of their own.
        let steps = dir.join(format!("{session}-{}", steps::FOLDER));
        let paths = files(&steps, steps::is_steps).0;
        beside.push((steps, paths));
        sessions.push(Kept {
            log: entry.path(),
            beside,
            bytes,
            written,
        });
    }
    sessions
}

impl Kept {
    /// Its records go last, and stay where something beside them could not be removed.
    fn remove(self) -> std::io::Result<()> {
        let mut gone = Ok(());
        for (dir, paths) in self.beside {
            for path in paths {
                gone = gone.and(std::fs::remove_file(path));
            }
            // It stays while anything else lies in it.
            let _ = std::fs::remove_dir(dir);
        }
        if let Some(summary) = summary_of(&self.log).filter(|it| it.exists()) {
            gone = gone.and(std::fs::remove_file(summary));
        }
        gone?;
        std::fs::remove_file(self.log)
    }
}

/// Removes from `dir` the sessions whose last record is more than `keep_days` days old, then the
/// oldest until all that is left takes at most `max_mb` million bytes; 0 is no limit. A session
/// goes whole, with all that is beside its records; a policy's steps, which have a limit of their own
/// ([`Records::with_policy_steps`]), do not count. `current`, the name of the session
/// that is starting, stays, and so does any that is still being written. Whatever the app did not
/// write, by its name, is not touched, wherever in `dir` it lies.
pub fn tidy_records(dir: &Path, current: &str, keep_days: u32, max_mb: u32) {
    let mut sessions = sessions(dir);
    let mut total: u64 = sessions.iter().map(|kept| kept.bytes).sum();
    sessions.retain(|kept| kept.log.file_stem().is_none_or(|name| name != current));
    sessions.sort_by_key(|kept| kept.written);
    let oldest = (keep_days > 0)
        .then(|| SystemTime::now() - Duration::from_secs(u64::from(keep_days) * 24 * 3600));
    for kept in sessions {
        let old = oldest.is_some_and(|oldest| kept.written < oldest);
        let over = max_mb > 0 && total > u64::from(max_mb) * 1_000_000;
        if !old && !over {
            break;
        }
        // Nothing is gained by it, and a session that starts beside this one has just made its.
        if !old && kept.bytes == 0 {
            continue;
        }
        if being_written(&kept.log) {
            continue;
        }
        total -= kept.bytes;
        // What cannot be removed now is tried again at the next session's start.
        let _ = kept.remove();
    }
}
