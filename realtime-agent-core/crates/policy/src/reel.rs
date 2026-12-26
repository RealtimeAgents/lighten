//! What a policy's engine was given and what the policy made of it, step by step from its first one
//! on. Whoever looks on can see any moment of it again ([`Reel::between`]) and run other code over it
//! ([`crate::Over`]): what ended a round is seldom what one thought to keep of it.
//!
//! It is in files: a minute of a screen that moves is some 60 MB, and a task lasts many. They are in the
//! computer's folder for what is temporary, for the user alone to read, and gone with the last one that
//! holds the reel. Past its limit the oldest part goes.

use std::collections::{HashMap, VecDeque};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bytes::Bytes;
use ra_protocol::{Frame, Micros, Rect};
use serde_json::{Value, json};

use crate::host::Template;
use crate::pixels::Picture;
use crate::replay::input;
use crate::{Input, Stepped};

/// The names of the folders, and how old one is that nobody holds any more: of a program that was killed.
const FOLDER: &str = "ra-reel-";
const LEFT_BEHIND: Duration = Duration::from_secs(24 * 3600);
/// The oldest part goes one file at a time.
const FILE_BYTES: u64 = 64 << 20;

/// One step of the engine.
#[derive(Debug, Clone, PartialEq)]
pub struct Shot {
    pub now_us: Micros,
    pub revision: u64,
    pub inputs: Vec<Input>,
    /// What the policy held after it.
    pub state: Value,
    /// The actions it decided on: the id of each, and its line, which begins with the policy's name for it.
    /// That a key it holds stays down is none.
    pub did: Vec<(String, String)>,
    pub said: Option<String>,
    /// Why its tick came to nothing.
    pub lost: Option<String>,
}

impl Shot {
    /// The step that `record` tells of ([`Stepped::record`]), with these inputs.
    pub(crate) fn of(record: &Value, inputs: Vec<Input>) -> Self {
        let outputs = || record["outputs"].as_array().into_iter().flatten();
        let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
        let act = |output: &Value| {
            let act = output.get("act").filter(|act| act["again"] != true)?;
            Some((text(&act["action_id"]), text(&act["line"])))
        };
        Self {
            now_us: record["now_us"].as_u64().unwrap_or(0),
            revision: record["revision"].as_u64().unwrap_or(0),
            inputs,
            state: record["state"].clone(),
            did: outputs().filter_map(act).collect(),
            said: outputs().find_map(|output| Some(text(output.get("said")?))),
            lost: record["tick"]["why"].as_str().map(String::from),
        }
    }

    /// The newest frame that came with it, and its picture.
    pub fn frame(&self) -> Option<(&Frame, &Bytes)> {
        self.inputs.iter().rev().find_map(|input| match input {
            Input::Frame { frame, jpeg } => Some((&**frame, jpeg)),
            _ => None,
        })
    }
}

/// A recording; the clones are the same one.
#[derive(Clone)]
pub struct Reel(Arc<Mutex<Inner>>);

struct Inner {
    folder: PathBuf,
    most: u64,
    files: VecDeque<Part>,
    next: u64,
    steps: VecDeque<Place>,
    /// The picture that was written last: a screen at rest has the same one again.
    last: Bytes,
    /// The pieces of the screen that the policy kept (`env.template`), by their names: when, where, and
    /// the picture they are of.
    kept: HashMap<String, (Micros, Rect, Bytes)>,
    /// It could not be written on: a disk that is full. What there is can still be read.
    ended: bool,
}

struct Part {
    number: u64,
    file: File,
    bytes: u64,
}

/// Where a step is.
#[derive(Clone, Copy)]
struct Place {
    now_us: Micros,
    file: u64,
    at: u64,
    /// It brought a picture.
    shows: bool,
}

impl Drop for Inner {
    fn drop(&mut self) {
        // Not every system removes a file that is open.
        self.files.clear();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl Reel {
    /// An empty one that holds so many bytes at most.
    pub fn new(most: u64) -> io::Result<Self> {
        static MADE: AtomicU64 = AtomicU64::new(0);
        let temporary = std::env::temp_dir();
        clear_up(&temporary);
        let (process, number) = (std::process::id(), MADE.fetch_add(1, Ordering::Relaxed));
        let folder = temporary.join(format!("{FOLDER}{process}-{number}"));
        // On Windows the computer's folder for what is temporary is the user's own.
        #[cfg_attr(windows, allow(unused_mut))]
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&folder)?;
        Ok(Self(Arc::new(Mutex::new(Inner {
            folder,
            most,
            files: VecDeque::new(),
            next: 0,
            steps: VecDeque::new(),
            last: Bytes::new(),
            kept: HashMap::new(),
            ended: false,
        }))))
    }

    /// The folder its files are in.
    pub fn folder(&self) -> PathBuf {
        self.held(|it| it.folder.clone())
    }

    fn held<T>(&self, with: impl FnOnce(&mut Inner) -> T) -> T {
        with(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Adds a step of the engine; `pictures` are those of its frames, in their order.
    pub fn add(&self, step: &Stepped, pictures: &[Bytes]) {
        let all = &step.record;
        // What the pictures answered is left out: code that runs over them asks them itself.
        let kept = json!({
            "now_us": all["now_us"], "revision": all["revision"], "inputs": all["inputs"],
            "state": all["state"], "outputs": all["outputs"], "tick": all["tick"],
        });
        let kept = kept.to_string();
        let now_us = all["now_us"].as_u64().unwrap_or(0);
        self.held(|it| {
            if !it.ended {
                it.ended = it.write(now_us, kept.as_bytes(), pictures).is_err();
            }
            for (name, rect) in all["tape"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(template)
            {
                it.kept.insert(name, (now_us, rect, it.last.clone()));
            }
        });
    }

    /// The pieces of the screen the policy had kept by then.
    pub(crate) fn templates(&self, by_us: Micros) -> HashMap<String, Template> {
        let kept = self.held(|it| it.kept.clone());
        let kept = (kept.into_iter()).filter(|(_, (at_us, ..))| *at_us <= by_us);
        kept.filter_map(|(name, (_, rect, jpeg))| {
            Some((name, Template::of(&Picture::decode(&jpeg)?, &rect)))
        })
        .collect()
    }

    /// From when to when it goes, on the engine's clock.
    pub fn span(&self) -> Option<(Micros, Micros)> {
        self.held(|it| Some((it.steps.front()?.now_us, it.steps.back()?.now_us)))
    }

    /// The steps from `from_us` to `to_us`, both in it. The first one that has a frame has its picture,
    /// from before when it brought none.
    pub fn between(&self, from_us: Micros, to_us: Micros) -> Vec<Shot> {
        let (folder, places) = self.held(|it| {
            let from = it.steps.partition_point(|step| step.now_us < from_us);
            let to = it.steps.partition_point(|step| step.now_us <= to_us);
            // A picture stays until the next.
            let shows = (0..from).rev().find(|at| it.steps[*at].shows);
            let places: Vec<(Place, bool)> = (shows.into_iter().map(|at| (it.steps[at], false)))
                .chain((from..to.max(from)).map(|at| (it.steps[at], true)))
                .collect();
            (it.folder.clone(), places)
        });
        let mut open: Option<(u64, File)> = None;
        let mut picture = Bytes::new();
        let mut shots = Vec::new();
        for (place, wanted) in places {
            // One that is gone by now, or cannot be read, is left out.
            let Ok(shot) = read(&folder, place, &mut open, &mut picture) else {
                continue;
            };
            if wanted {
                shots.push(shot);
            }
        }
        shots
    }
}

impl Inner {
    fn write(&mut self, now_us: Micros, step: &[u8], pictures: &[Bytes]) -> io::Result<()> {
        if self
            .files
            .back()
            .is_none_or(|part| part.bytes >= FILE_BYTES)
        {
            let number = self.next;
            self.next += 1;
            self.files.push_back(Part {
                number,
                file: File::create_new(part_path(&self.folder, number))?,
                bytes: 0,
            });
        }
        let mut shows = false;
        let mut bytes = Vec::with_capacity(step.len() + 16);
        put(&mut bytes, step);
        for picture in pictures {
            let same = picture.as_ptr() == self.last.as_ptr() && picture.len() == self.last.len();
            put(&mut bytes, if same { &[] } else { picture });
            shows |= !same;
            self.last = picture.clone();
        }
        let part = self.files.back_mut().expect("there is one by now");
        part.file.write_all(&bytes)?;
        let at = part.bytes;
        part.bytes += bytes.len() as u64;
        self.steps.push_back(Place {
            now_us,
            file: part.number,
            at,
            shows,
        });
        while self.files.len() > 1 && self.files.iter().map(|it| it.bytes).sum::<u64>() > self.most
        {
            let gone = self.files.pop_front().expect("seen just now").number;
            while (self.steps.front()).is_some_and(|step| step.file == gone) {
                self.steps.pop_front();
            }
            let _ = fs::remove_file(part_path(&self.folder, gone));
        }
        Ok(())
    }
}

/// The name and the place of a piece of the screen that was kept in a step, from its tape.
fn template((key, answer): (&String, &Value)) -> Option<(String, Rect)> {
    let (name, place) = key.strip_prefix("template:")?.rsplit_once('@')?;
    let sides: Vec<f64> = place
        .split(',')
        .filter_map(|side| side.parse().ok())
        .collect();
    let [x, y, w, h] = sides[..] else {
        return None;
    };
    (answer["known"] == true).then(|| (name.into(), Rect { x, y, w, h }))
}

fn part_path(folder: &Path, number: u64) -> PathBuf {
    folder.join(number.to_string())
}

/// Its length, and it.
fn put(to: &mut Vec<u8>, bytes: &[u8]) {
    to.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    to.extend_from_slice(bytes);
}

fn take(from: &mut File) -> io::Result<Vec<u8>> {
    let mut length = [0; 4];
    from.read_exact(&mut length)?;
    let mut bytes = vec![0; u32::from_le_bytes(length) as usize];
    from.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// The step at `place`. `picture` is the one before it, and then its own.
fn read(
    folder: &Path,
    place: Place,
    open: &mut Option<(u64, File)>,
    picture: &mut Bytes,
) -> io::Result<Shot> {
    if open
        .as_ref()
        .is_none_or(|(number, _)| *number != place.file)
    {
        *open = Some((place.file, File::open(part_path(folder, place.file))?));
    }
    let (_, file) = open.as_mut().expect("opened just now");
    file.seek(SeekFrom::Start(place.at))?;
    let record: Value = serde_json::from_slice(&take(file)?)?;
    let mut inputs = Vec::new();
    for value in record["inputs"].as_array().into_iter().flatten() {
        let mut one = input(value).map_err(io::Error::other)?;
        if let Input::Frame { jpeg, .. } = &mut one {
            let own = take(file)?;
            if !own.is_empty() {
                *picture = own.into();
            }
            *jpeg = picture.clone();
        }
        inputs.push(one);
    }
    Ok(Shot::of(&record, inputs))
}

/// Removes what programs that were killed have left.
fn clear_up(temporary: &Path) {
    for one in fs::read_dir(temporary).into_iter().flatten().flatten() {
        let ours = one.file_name().to_string_lossy().starts_with(FOLDER);
        let changed = one.metadata().and_then(|it| it.modified());
        let old = changed.is_ok_and(|at| at.elapsed().is_ok_and(|it| it > LEFT_BEHIND));
        if ours && old {
            let _ = fs::remove_dir_all(one.path());
        }
    }
}
