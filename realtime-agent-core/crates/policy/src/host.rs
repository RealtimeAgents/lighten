//! The answers to a policy's questions (`env`), from what the engine has seen. While a call of
//! the policy runs, the engine's [`World`] is here; every answer is a fact kept with what it
//! rests on, and every answer computed from a frame's picture goes on the step's tape, so that a
//! replay gets the same answers without the picture.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::Arc;

use bytes::Bytes;
use ra_protocol::{Changed, ElementRole, Elements, Frame, FrameId, Micros, Rect};
use serde_json::{Value, json};

use crate::act::Sent;
use crate::facts::{
    CONTROLS, FRAME, Fact, Facts, Source, TIME, derived_key, outcome_key, overlaps,
};
use crate::js::Host;
use crate::pixels::{self, Picture};

/// How many crops' text is kept by their pixels, and of how many places what was read there last.
const CROPS_KEPT: usize = 256;
/// How many samples a track keeps, and how far back its speed looks.
const TRACK_SAMPLES: usize = 8;
/// How many templates a policy keeps: each is a piece of the screen, up to all of it, held in
/// this process.
const TEMPLATES_KEPT: usize = 32;
const TRACK_SPAN_US: Micros = 1_000_000;
/// How many of a policy's actions are looked through on every step.
const SENT_KEPT: usize = 300;
/// The most columns, and the most rows, of `env.cells`.
const MOST_CELLS: u64 = 200;
/// The most pixels `env.pixels` answers at once: a line across a frame, or a small place. Each
/// is three numbers of JSON for the policy to read.
const MOST_PIXELS: u64 = 4096;

/// The newest frame.
#[derive(Debug, Clone)]
pub(crate) struct Seen {
    pub meta: Frame,
    pub jpeg: Bytes,
    /// Decoded the first time a question needs it.
    pub picture: Option<Arc<Picture>>,
    /// How long after it was taken it came in.
    pub late_us: Micros,
}

/// The answers computed from pictures in one step: kept for the records, or, in a replay, read
/// from them.
#[derive(Debug, Clone)]
pub(crate) enum Tape {
    Live(BTreeMap<String, Value>),
    Replay(BTreeMap<String, Value>),
}

/// A place whose text the shell was asked for.
#[derive(Debug, Clone)]
pub(crate) struct PendingRead {
    pub rect: Rect,
    /// The crop's pixels, to keep its text by them.
    pub crop: Option<u64>,
    /// The place changed after the frame it was asked of: its text, when it comes, is what was
    /// there, not what is.
    pub stale: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Ocr {
    /// The request the shell has, and when the frame was taken that it reads. There is one at a
    /// time: the shell reads one after another, so a second would only wait behind the first, and
    /// tell what was on the screen before that.
    pub under_way: Option<(u64, Micros)>,
    /// The places it reads, by the key of the text question.
    pub pending: HashMap<String, PendingRead>,
    /// What was read in a place last and when that was on the screen, oldest first: all that is
    /// known of one that changes sooner than it can be read.
    last: VecDeque<(String, Value, Micros)>,
    /// Text read before, by the crop's pixels, oldest first: the lines, and the corner of the
    /// place they were read in, which their rectangles are measured from.
    pub by_crop: VecDeque<(u64, [f64; 2], Value)>,
    /// Places the shell could not read, until they change.
    pub failed: HashMap<String, (Rect, String)>,
    pub next_request: u64,
}

impl Ocr {
    /// The answer to a request came: when the frame it read was taken, or `None` when the request
    /// is another engine's.
    pub fn came(&mut self, request_id: u64) -> Option<Micros> {
        let (_, taken_us) = self.under_way.take_if(|(id, _)| *id == request_id)?;
        Some(taken_us)
    }

    /// Another picture stands where the places were: nothing read, or being read, is of it.
    pub fn elsewhere(&mut self) {
        self.pending.clear();
        self.last.clear();
        self.failed.clear();
    }

    /// Keeps the lines read under `key` as the last ones known of that place.
    pub fn keep_last(&mut self, key: &str, lines: Value, taken_us: Micros) {
        self.last.retain(|(of, ..)| of != key);
        self.last.push_back((key.into(), lines, taken_us));
        if self.last.len() > CROPS_KEPT {
            self.last.pop_front();
        }
    }

    /// Keeps the lines read in the place at `rect` by the pixels of its crop.
    pub fn keep(&mut self, crop: u64, rect: &Rect, lines: Value) {
        self.by_crop.retain(|(known, ..)| *known != crop);
        self.by_crop.push_back((crop, [rect.x, rect.y], lines));
        if self.by_crop.len() > CROPS_KEPT {
            self.by_crop.pop_front();
        }
    }

    /// The lines read before from these pixels, placed in `rect`: the same pixels in another
    /// place are the same text there, not where it was first read.
    fn lines_of(&self, crop: u64, rect: &Rect) -> Option<Value> {
        let (_, [x, y], lines) = self.by_crop.iter().find(|(known, ..)| *known == crop)?;
        let (dx, dy) = (rect.x - x, rect.y - y);
        let mut lines = lines.clone();
        for line in lines.as_array_mut().into_iter().flatten() {
            line["rect"][0] = json!(num(&line["rect"][0]) + dx);
            line["rect"][1] = json!(num(&line["rect"][1]) + dy);
        }
        Some(lines)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Template {
    pub picture: Option<Picture>,
    pub width: u32,
    pub height: u32,
}

impl Template {
    pub fn of(whole: &Picture, rect: &Rect) -> Self {
        let piece = whole.crop(rect);
        let (width, height) = (piece.width, piece.height);
        Self {
            picture: Some(piece),
            width,
            height,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Sample {
    pub frame: FrameId,
    pub at_us: Micros,
    pub x: f64,
    pub y: f64,
}

/// What the engine knows of the screen and its own actions.
#[derive(Debug, Clone)]
pub(crate) struct World {
    pub frame: Option<Seen>,
    pub facts: Facts,
    pub ocr: Ocr,
    pub tracks: HashMap<String, VecDeque<Sample>>,
    pub templates: HashMap<String, Template>,
    /// The policy's actions, oldest first.
    pub sent: Vec<Sent>,
    /// The last action of each name among those that `sent` has let go of.
    pub past: HashMap<String, Sent>,
    pub tape: Tape,
    pub now_us: Micros,
    pub started_us: Micros,
}

impl World {
    /// `first_request` is the id of the text request before the engine's first.
    pub fn new(now_us: Micros, replay: bool, first_request: u64) -> Self {
        Self {
            frame: None,
            facts: Facts::default(),
            ocr: Ocr {
                next_request: first_request,
                ..Ocr::default()
            },
            tracks: HashMap::new(),
            templates: HashMap::new(),
            sent: Vec::new(),
            past: HashMap::new(),
            tape: if replay {
                Tape::Replay(BTreeMap::new())
            } else {
                Tape::Live(BTreeMap::new())
            },
            now_us,
            started_us: now_us,
        }
    }

    /// The app in front on the newest frame, by its process.
    pub fn front(&self) -> Option<i64> {
        Some(self.frame.as_ref()?.meta.frontmost.as_ref()?.pid)
    }

    /// The latest action of this name.
    pub fn latest(&self, name: &str) -> Option<&Sent> {
        (self.sent.iter().rev())
            .find(|sent| sent.name == name)
            .or_else(|| self.past.get(name))
    }

    /// Puts what is over long ago out of the way of every step: a policy may run for hours. Of
    /// each name the last action stays known, and every one that must not happen twice.
    pub fn tidy(&mut self) {
        self.facts.tidy();
        let mut old = self.sent.len().saturating_sub(SENT_KEPT);
        if old == 0 {
            return;
        }
        let past = &mut self.past;
        self.sent.retain(|sent| {
            let goes = old > 0 && sent.over() && !sent.consequential;
            old = old.saturating_sub(1);
            if goes {
                past.insert(sent.name.clone(), sent.clone());
            }
            !goes
        });
    }

    /// The newest frame's picture, decoded once. `None` in a replay, and when there is none.
    fn picture(&mut self) -> Option<Arc<Picture>> {
        if matches!(self.tape, Tape::Replay(_)) {
            return None;
        }
        let seen = self.frame.as_mut()?;
        if seen.picture.is_none() {
            seen.picture = Picture::decode(&seen.jpeg).map(Arc::new);
        }
        seen.picture.clone()
    }

    /// An answer computed from the newest picture, under `key`: put on the tape, or read from it.
    fn read_picture(
        &mut self,
        key: &str,
        compute: impl FnOnce(&Picture) -> Value,
    ) -> Result<Value, String> {
        if let Tape::Replay(tape) = &self.tape {
            return tape
                .get(key)
                .cloned()
                .ok_or_else(|| format!("the records hold no answer for {key}"));
        }
        let answer = match self.picture() {
            Some(picture) => compute(&picture),
            None => json!({"known": false}),
        };
        if let Tape::Live(tape) = &mut self.tape {
            tape.insert(key.to_string(), answer.clone());
        }
        Ok(answer)
    }
}

/// What a call of the policy read.
#[derive(Debug, Clone, Default)]
pub(crate) struct Log {
    /// Every place a fact it read rests on.
    pub read: Vec<Rect>,
    /// Text to ask the shell for: the question's key, the place and the crop's pixels.
    pub ocr: Vec<(String, Rect, Option<u64>)>,
    /// The keys of the facts it read.
    pub keys: BTreeSet<String>,
}

/// A fact being derived: what its function has read so far.
#[derive(Debug, Clone)]
struct Deriving {
    name: String,
    depends: BTreeSet<String>,
    rects: Vec<Rect>,
    sources: BTreeSet<SourceOrd>,
    doubtful: bool,
}

/// [`Source`] in a set, in the order of its declaration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct SourceOrd(u8);

impl From<Source> for SourceOrd {
    fn from(source: Source) -> Self {
        SourceOrd(source as u8)
    }
}

const SOURCES: [Source; 6] = [
    Source::Controls,
    Source::Ocr,
    Source::Pixels,
    Source::Time,
    Source::Receipts,
    Source::Derived,
];

pub(crate) struct TickHost {
    pub world: World,
    pub log: Log,
    queries: u32,
    limit: u32,
    stack: Vec<Deriving>,
}

impl TickHost {
    pub fn new(world: World, limit: u32) -> Self {
        Self {
            world,
            log: Log::default(),
            queries: 0,
            limit,
            stack: Vec::new(),
        }
    }

    /// The call read the fact `key`, which rests on `rects` and comes from `sources`.
    fn note(&mut self, key: &str, rects: &[Rect], sources: &[Source]) {
        for deriving in &mut self.stack {
            deriving.depends.insert(key.to_string());
            deriving.rects.extend_from_slice(rects);
            deriving
                .sources
                .extend(sources.iter().map(|&source| SourceOrd::from(source)));
        }
        self.log.read.extend_from_slice(rects);
        self.log.keys.insert(key.to_string());
    }

    /// The facts being derived rest on a question with no answer, or with more than one.
    fn doubt(&mut self) {
        for deriving in &mut self.stack {
            deriving.doubtful = true;
        }
    }

    /// A time on the shell's clock, on the policy's: milliseconds since the policy started, as
    /// `env.now()` counts them; before it, below zero.
    fn policy_ms(&self, at_us: Micros) -> i64 {
        (at_us as i64 - self.world.started_us as i64).div_euclid(1000)
    }

    fn frame(&self) -> Result<&Seen, String> {
        self.world
            .frame
            .as_ref()
            .ok_or_else(|| "no frame has come yet".to_string())
    }

    /// A fact kept under `key`, or `compute`d and kept.
    fn cached(
        &mut self,
        key: String,
        rects: Vec<Rect>,
        sources: &[Source],
        compute: impl FnOnce(&mut World) -> Result<Value, String>,
    ) -> Result<Value, String> {
        if let Some(fact) = self.world.facts.get(&key) {
            let (value, rects, sources) =
                (fact.value.clone(), fact.rects.clone(), fact.sources.clone());
            self.note(&key, &rects, &sources);
            return Ok(value);
        }
        let value = compute(&mut self.world)?;
        let frame = self.frame()?.meta.frame_id;
        let fact = Fact {
            value: value.clone(),
            sources: sources.to_vec(),
            frame,
            observed_us: self.world.now_us,
            rects: rects.clone(),
            depends: Vec::new(),
            doubtful: false,
        };
        self.world.facts.put(key.clone(), fact);
        self.note(&key, &rects, sources);
        Ok(value)
    }

    fn answer(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "now" => {
                self.note(TIME, &[], &[Source::Time]);
                Ok(json!(
                    (self.world.now_us.saturating_sub(self.world.started_us)) / 1000
                ))
            }
            "frame" => {
                self.note(FRAME, &[], &[]);
                let frame = &self.frame()?.meta;
                Ok(json!({
                    "id": frame.frame_id,
                    "width": frame.geometry.image[0],
                    "height": frame.geometry.image[1],
                    "pointer": frame.pointer,
                    "captured_ms": self.policy_ms(frame.captured_us),
                }))
            }
            "control" => self.control(args, false),
            "controls" => self.control(args, true),
            "text" => {
                let rect = self.rect(args)?;
                self.text(rect)
            }
            "number" => match (args.get("text"), args.get("rect")) {
                (Some(Value::String(text)), _) => Ok(json!({
                    "known": true,
                    "value": first_number(text),
                })),
                (_, Some(rect)) => {
                    let rect = self.rect(rect)?;
                    let mut read = self.text(rect)?;
                    // Two numbers in the place: which one is meant is not known. A page can
                    // write "was 49,000" before the price.
                    let number = |read: &Value| {
                        let text = read["text"].as_str()?;
                        // A nought that stands alone is read as the letter: here a number is asked for.
                        let is_nought = ["o", "O", "ø", "Ø"].contains(&text.trim());
                        let written = if is_nought { vec![0.0] } else { numbers(text) };
                        Some(json!({
                            "value": written.first(),
                            "text": text,
                            "ambiguous": written.len() > 1,
                        }))
                    };
                    if let Some(mut number) = number(&read) {
                        number["known"] = json!(true);
                        return Ok(number);
                    }
                    if let Some(mut last) = number(&read["last"]) {
                        last["age_ms"] = read["last"]["age_ms"].take();
                        read["last"] = last;
                    }
                    Ok(read)
                }
                _ => Err("number takes a text or a rectangle [x, y, w, h]".into()),
            },
            "find" => {
                let wanted = args["text"]
                    .as_str()
                    .ok_or("find takes the text to find first")?
                    .to_lowercase();
                let rect = self.rect(&args["rect"])?;
                let read = self.text(rect)?;
                if read["known"] != json!(true) {
                    return Ok(read);
                }
                let hits: Vec<&Value> = read["lines"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|line| {
                        line["text"]
                            .as_str()
                            .is_some_and(|text| text.to_lowercase().contains(&wanted))
                    })
                    .collect();
                Ok(match hits.as_slice() {
                    [] => json!({"known": true, "found": false, "ambiguous": false}),
                    [hit, rest @ ..] => {
                        let r = &hit["rect"];
                        let (x, y, w, h) = (num(&r[0]), num(&r[1]), num(&r[2]), num(&r[3]));
                        json!({
                            "known": true,
                            "found": true,
                            "ambiguous": !rest.is_empty(),
                            "text": hit["text"],
                            "rect": r,
                            "x": x + w / 2.0,
                            "y": y + h / 2.0,
                        })
                    }
                })
            }
            "color" => {
                let (rect, rgb, tolerance) = self.color_args(args)?;
                self.color(rect, rgb, tolerance)
            }
            "blobs" => {
                let (rect, rgb, tolerance) = self.color_args(args)?;
                let min_area = args["min_area"].as_u64().unwrap_or(1);
                let key = format!(
                    "blobs@{}#{}#{tolerance}#{min_area}",
                    rect_key(&rect),
                    rgb_key(rgb)
                );
                let tape = key.clone();
                self.cached(key, vec![rect], &[Source::Pixels], move |world| {
                    world.read_picture(&tape, |picture| {
                        pixels::blobs(picture, &rect, rgb, tolerance, min_area)
                    })
                })
            }
            "template" => {
                let name = args["name"]
                    .as_str()
                    .ok_or("template takes a name first")?
                    .to_string();
                if let Some(template) = self.world.templates.get(&name) {
                    return Ok(
                        json!({"known": true, "width": template.width, "height": template.height}),
                    );
                }
                if args["rect"].is_null() {
                    return Ok(json!({"known": false}));
                }
                if self.world.templates.len() >= TEMPLATES_KEPT {
                    return Err(format!("a policy keeps at most {TEMPLATES_KEPT} templates"));
                }
                let rect = self.rect(&args["rect"])?;
                let key = format!("template:{name}@{}", rect_key(&rect));
                let crop = (!matches!(self.world.tape, Tape::Replay(_)))
                    .then(|| self.world.picture().map(|picture| picture.crop(&rect)))
                    .flatten();
                let answer = self.world.read_picture(&key, |picture| {
                    let crop = picture.crop(&rect);
                    json!({"known": true, "width": crop.width, "height": crop.height})
                })?;
                if answer["known"] == json!(true) {
                    self.world.templates.insert(
                        name,
                        Template {
                            picture: crop,
                            width: answer["width"].as_u64().unwrap_or(0) as u32,
                            height: answer["height"].as_u64().unwrap_or(0) as u32,
                        },
                    );
                }
                Ok(answer)
            }
            "match" => {
                let name = args["name"]
                    .as_str()
                    .ok_or("match takes a template's name first")?
                    .to_string();
                let rect = self.rect(&args["rect"])?;
                let min_score = args["min_score"].as_f64().unwrap_or(0.9).clamp(0.0, 1.0);
                let template = self.world.templates.get(&name).cloned().ok_or_else(|| {
                    format!("no template is called {name}: make it with env.template(name, rect)")
                })?;
                let key = format!("match:{name}@{}#{min_score}", rect_key(&rect));
                let tape = key.clone();
                self.cached(key, vec![rect], &[Source::Pixels], move |world| {
                    world.read_picture(&tape, |picture| match &template.picture {
                        Some(template) => {
                            pixels::find_template(picture, template, &rect, min_score)
                        }
                        None => json!({"found": false, "ambiguous": false, "score": 0.0}),
                    })
                })
            }
            "track" => {
                let name = args["name"]
                    .as_str()
                    .ok_or("track takes a name first")?
                    .to_string();
                let (rect, rgb, tolerance) = self.color_args(args)?;
                let seen = self.color(rect, rgb, tolerance)?;
                let frame = self.frame()?.meta.clone();
                self.note(FRAME, &[], &[]);
                let samples = self.world.tracks.entry(name).or_default();
                if seen["found"] == json!(true)
                    && samples
                        .back()
                        .is_none_or(|last| last.frame < frame.frame_id)
                {
                    samples.push_back(Sample {
                        frame: frame.frame_id,
                        at_us: frame.captured_us,
                        x: num(&seen["x"]),
                        y: num(&seen["y"]),
                    });
                    if samples.len() > TRACK_SAMPLES {
                        samples.pop_front();
                    }
                }
                // A target not seen is an answer, not a question left open.
                let Some(last) = samples.back().copied() else {
                    return Ok(json!({"found": false}));
                };
                let first = samples
                    .iter()
                    .find(|sample| last.at_us - sample.at_us <= TRACK_SPAN_US)
                    .copied()
                    .unwrap_or(last);
                let seconds = (last.at_us - first.at_us) as f64 / 1e6;
                let (vx, vy) = if seconds > 0.0 {
                    ((last.x - first.x) / seconds, (last.y - first.y) / seconds)
                } else {
                    (0.0, 0.0)
                };
                Ok(json!({
                    "found": seen["found"] == json!(true),
                    "x": last.x,
                    "y": last.y,
                    "vx": vx,
                    "vy": vy,
                    "samples": samples.len(),
                    "age_ms": (frame.captured_us.saturating_sub(last.at_us)) / 1000,
                }))
            }
            "pixel" => {
                let (x, y) = (num(&args[0]), num(&args[1]));
                let rect = Rect {
                    x: x.floor(),
                    y: y.floor(),
                    w: 1.0,
                    h: 1.0,
                };
                let key = format!("pixel@{}", rect_key(&rect));
                let tape = key.clone();
                self.cached(key, vec![rect], &[Source::Pixels], move |world| {
                    world.read_picture(&tape, |picture| match pixels::pixel(picture, x, y) {
                        Some(rgb) => json!(rgb),
                        None => Value::Null,
                    })
                })
            }
            "pixels" => {
                let rect = self.rect(args)?;
                if rect.w * rect.h > MOST_PIXELS as f64 {
                    return Err(format!(
                        "pixels reads at most {MOST_PIXELS} pixels a call: a line, or a small place"
                    ));
                }
                let key = format!("pixels@{}", rect_key(&rect));
                let tape = key.clone();
                self.cached(key, vec![rect], &[Source::Pixels], move |world| {
                    world.read_picture(&tape, |picture| {
                        let crop = picture.crop(&rect);
                        json!({"known": true, "width": crop.width, "height": crop.height, "rgb": crop.rgb})
                    })
                })
            }
            "cells" => {
                let rect = self.rect(&args["rect"])?;
                let side = |name: &str, length: f64| {
                    args[name]
                        .as_u64()
                        .filter(|n| (1..=MOST_CELLS).contains(n) && length / *n as f64 >= 2.0)
                        .ok_or(format!(
                            "cells takes the numbers of columns and rows, each 1 to {MOST_CELLS}, of cells at least 2 pixels a side"
                        ))
                };
                let (cols, rows) = (side("cols", rect.w)?, side("rows", rect.h)?);
                let classes = classes(&args["classes"])?;
                let tolerance = args["tolerance"].as_u64().unwrap_or(24).min(255) as u8;
                let named: Vec<String> = classes
                    .iter()
                    .map(|(class, colors)| {
                        let colors: Vec<String> = colors.iter().map(|rgb| rgb_key(*rgb)).collect();
                        format!("{class}:{}", colors.join("|"))
                    })
                    .collect();
                let key = format!(
                    "cells@{}#{cols}x{rows}#{}#{tolerance}",
                    rect_key(&rect),
                    named.join(";")
                );
                let tape = key.clone();
                self.cached(key, vec![rect], &[Source::Pixels], move |world| {
                    world.read_picture(&tape, |picture| {
                        pixels::cells(picture, &rect, [cols, rows], &classes, tolerance)
                    })
                })
            }
            "changed" => {
                let rect = self.rect(args)?;
                self.note(FRAME, &[rect], &[]);
                Ok(json!(match &self.frame()?.meta.changed {
                    Changed::Everything {} => true,
                    Changed::Nothing {} => false,
                    Changed::Rects { rects } =>
                        rects.iter().any(|changed| overlaps(changed, &rect)),
                }))
            }
            "outcome" => {
                let name = args.as_str().ok_or("outcome takes an action's name")?;
                self.note(&outcome_key(name), &[], &[Source::Receipts]);
                Ok(match self.world.latest(name) {
                    None => json!({"status": "none"}),
                    Some(sent) => {
                        let mut outcome = sent.outcome();
                        outcome["posted_ms"] =
                            json!(sent.inject_start_us.map(|at| self.policy_ms(at)));
                        outcome
                    }
                })
            }
            "fact.cached" => {
                let name = args.as_str().ok_or("fact takes a name")?;
                let key = derived_key(name);
                match self.world.facts.get(&key) {
                    Some(fact) => {
                        let (value, rects, sources) =
                            (fact.value.clone(), fact.rects.clone(), fact.sources.clone());
                        if fact.doubtful {
                            self.doubt();
                        }
                        self.note(&key, &rects, &sources);
                        Ok(json!({"hit": true, "value": value}))
                    }
                    None => Ok(json!({"hit": false})),
                }
            }
            "fact.begin" => {
                let name = args.as_str().ok_or("fact takes a name")?.to_string();
                if self.stack.iter().any(|deriving| deriving.name == name) {
                    return Err(format!("fact_{name} reads itself"));
                }
                self.stack.push(Deriving {
                    name,
                    depends: BTreeSet::new(),
                    rects: Vec::new(),
                    sources: BTreeSet::new(),
                    doubtful: false,
                });
                Ok(Value::Null)
            }
            "fact.abort" => {
                self.stack.pop();
                Ok(Value::Null)
            }
            "fact.end" => {
                let deriving = self
                    .stack
                    .pop()
                    .filter(|deriving| args["name"] == json!(deriving.name))
                    .ok_or("a fact ended that had not begun")?;
                let key = derived_key(&deriving.name);
                let mut sources: Vec<Source> = deriving
                    .sources
                    .iter()
                    .map(|source| SOURCES[source.0 as usize])
                    .collect();
                sources.push(Source::Derived);
                let fact = Fact {
                    value: args["value"].clone(),
                    sources: sources.clone(),
                    frame: self.frame().map_or(0, |seen| seen.meta.frame_id),
                    observed_us: self.world.now_us,
                    rects: deriving.rects.clone(),
                    depends: deriving.depends.into_iter().collect(),
                    doubtful: deriving.doubtful,
                };
                self.world.facts.put(key.clone(), fact);
                self.note(&key, &deriving.rects, &sources);
                Ok(Value::Null)
            }
            other => Err(format!("env has no question called {other}")),
        }
    }

    fn color_args(&self, args: &Value) -> Result<(Rect, [u8; 3], u8), String> {
        let rect = self.rect(&args["rect"])?;
        let rgb = args["rgb"]
            .as_array()
            .filter(|rgb| rgb.len() == 3)
            .ok_or("a colour is [r, g, b], each 0 to 255")?;
        let channel = |value: &Value| value.as_u64().filter(|v| *v <= 255).map(|v| v as u8);
        let rgb = [channel(&rgb[0]), channel(&rgb[1]), channel(&rgb[2])];
        let [Some(r), Some(g), Some(b)] = rgb else {
            return Err("a colour is [r, g, b], each 0 to 255".into());
        };
        let tolerance = args["tolerance"].as_u64().unwrap_or(24).min(255) as u8;
        Ok((rect, [r, g, b], tolerance))
    }

    fn color(&mut self, rect: Rect, rgb: [u8; 3], tolerance: u8) -> Result<Value, String> {
        let key = format!("color@{}#{}#{tolerance}", rect_key(&rect), rgb_key(rgb));
        let tape = key.clone();
        self.cached(key, vec![rect], &[Source::Pixels], move |world| {
            world.read_picture(&tape, |picture| {
                pixels::color(picture, &rect, rgb, tolerance)
            })
        })
    }

    /// A rectangle `[x, y, w, h]` of the policy's, as whole pixels inside the newest frame.
    fn rect(&self, value: &Value) -> Result<Rect, String> {
        let parts = value
            .as_array()
            .filter(|parts| parts.len() == 4 && parts.iter().all(Value::is_number))
            .ok_or("a rectangle is [x, y, w, h] in the frame's pixels")?;
        let [width, height] = self.frame()?.meta.geometry.image.map(f64::from);
        let (x, y) = (num(&parts[0]).floor(), num(&parts[1]).floor());
        let (right, bottom) = (
            (num(&parts[0]) + num(&parts[2])).ceil().min(width),
            (num(&parts[1]) + num(&parts[3])).ceil().min(height),
        );
        let (x, y) = (x.max(0.0), y.max(0.0));
        if right <= x || bottom <= y {
            return Err(format!(
                "the rectangle {value} is not inside the {width}x{height} frame"
            ));
        }
        Ok(Rect {
            x,
            y,
            w: right - x,
            h: bottom - y,
        })
    }

    fn text(&mut self, rect: Rect) -> Result<Value, String> {
        let key = format!("text@{}", rect_key(&rect));
        if let Some(fact) = self.world.facts.get(&key) {
            let (value, rects) = (fact.value.clone(), fact.rects.clone());
            self.note(&key, &rects, &[Source::Ocr]);
            return Ok(value);
        }
        self.note(&key, &[rect], &[Source::Ocr]);
        if let Some((_, reason)) = self.world.ocr.failed.get(&key) {
            return Ok(json!({"known": false, "error": reason}));
        }
        if self
            .world
            .ocr
            .pending
            .get(&key)
            .is_some_and(|pending| !pending.stale)
        {
            return Ok(self.unread(&key));
        }
        let crop_key = format!("crop@{}", rect_key(&rect));
        let crop = self
            .world
            .read_picture(&crop_key, |picture| json!(picture.crop_hash(&rect)))?
            .as_u64();
        if let Some(lines) = crop.and_then(|crop| self.world.ocr.lines_of(crop, &rect)) {
            let value = text_answer(&lines);
            let frame = self.frame()?.meta.frame_id;
            let fact = Fact {
                value: value.clone(),
                sources: vec![Source::Ocr],
                frame,
                observed_us: self.world.now_us,
                rects: vec![rect],
                depends: Vec::new(),
                doubtful: false,
            };
            self.world.facts.put(key, fact);
            return Ok(value);
        }
        if !self.log.ocr.iter().any(|(wanted, _, _)| *wanted == key) {
            self.log.ocr.push((key.clone(), rect, crop));
        }
        Ok(self.unread(&key))
    }

    /// The answer for a place whose text is still to come, with what was read there last. A fact
    /// made from it is made anew on the next tick: it may ask then for what cannot be asked now.
    fn unread(&mut self, key: &str) -> Value {
        self.note(TIME, &[], &[Source::Time]);
        let mut answer = json!({"known": false, "pending": true});
        let last = self.world.ocr.last.iter().find(|(of, ..)| of == key);
        if let Some((_, lines, taken_us)) = last {
            let read = text_answer(lines);
            answer["last"] = json!({
                "text": read["text"],
                "lines": read["lines"],
                "age_ms": self.world.now_us.saturating_sub(*taken_us) / 1000,
            });
        }
        answer
    }

    fn control(&mut self, args: &Value, all: bool) -> Result<Value, String> {
        let role = match &args["role"] {
            Value::Null => None,
            role => Some(
                serde_json::from_value::<ElementRole>(role.clone())
                    .map_err(|_| format!("{role} is not a role of the controls table"))?,
            ),
        };
        let name = args["name"].as_str();
        let contains = args["contains"].as_str().map(str::to_lowercase);
        let elements: Option<Elements> = self.frame()?.meta.fresh_elements().cloned();
        let found: Vec<Value> = elements
            .iter()
            .flat_map(|elements| &elements.items)
            .filter(|element| role.is_none_or(|role| element.role == role))
            .filter(|element| name.is_none_or(|name| element.name.as_deref() == Some(name)))
            .filter(|element| {
                contains.as_ref().is_none_or(|part| {
                    element
                        .name
                        .as_deref()
                        .is_some_and(|name| name.to_lowercase().contains(part))
                })
            })
            .map(|element| {
                json!({
                    "role": element.role,
                    "name": element.name,
                    "value": element.value,
                    "enabled": element.enabled,
                    "rect": [element.rect.x, element.rect.y, element.rect.w, element.rect.h],
                    "x": element.rect.x + element.rect.w / 2.0,
                    "y": element.rect.y + element.rect.h / 2.0,
                })
            })
            .collect();
        let rects: Vec<Rect> = found
            .iter()
            .map(|found| Rect {
                x: num(&found["rect"][0]),
                y: num(&found["rect"][1]),
                w: num(&found["rect"][2]),
                h: num(&found["rect"][3]),
            })
            .collect();
        self.note(CONTROLS, &rects, &[Source::Controls]);
        // Not found in a table that was cut short, or not read: not known.
        let complete = elements
            .as_ref()
            .is_some_and(|elements| !elements.truncated);
        let known = !found.is_empty() || complete;
        if all {
            return Ok(json!({"known": known, "items": found}));
        }
        Ok(match found.as_slice() {
            [] => json!({"known": known, "found": false, "ambiguous": false}),
            [one] => {
                let mut one = one.clone();
                one["known"] = json!(true);
                one["found"] = json!(true);
                one["ambiguous"] = json!(false);
                one
            }
            [first, ..] => {
                let mut first = first.clone();
                first["known"] = json!(true);
                first["found"] = json!(true);
                first["ambiguous"] = json!(true);
                first["count"] = json!(found.len());
                first
            }
        })
    }
}

impl Host for TickHost {
    fn query(&mut self, name: &str, args: &str) -> Result<String, String> {
        self.queries += 1;
        if self.queries > self.limit {
            return Err(format!("a tick asks env at most {} times", self.limit));
        }
        let args: Value =
            serde_json::from_str(args).map_err(|error| format!("bad arguments: {error}"))?;
        let answer = self.answer(name, &args)?;
        if !name.starts_with("fact.") && name != "outcome" {
            let unknown = answer["known"] == json!(false) && answer["pending"] != json!(true);
            if unknown || answer["ambiguous"] == json!(true) {
                self.doubt();
            }
        }
        Ok(answer.to_string())
    }
}

/// The answer to a text question, from the lines the shell read.
pub(crate) fn text_answer(lines: &Value) -> Value {
    let text: Vec<&str> = lines
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|line| line["text"].as_str())
        .collect();
    json!({"known": true, "text": text.join("\n"), "lines": lines})
}

/// The classes of `env.cells`: `{"s": [r, g, b], ".": [[r, g, b], [r, g, b]]}`, each named
/// by one character and drawn in one colour or several.
fn classes(value: &Value) -> Result<Vec<pixels::Class>, String> {
    let wrong = || {
        "cells takes its classes as {\"s\": [r, g, b], \".\": [[r, g, b], [r, g, b]]}: each named by one character, its colours [r, g, b], each 0 to 255".to_string()
    };
    let object = value
        .as_object()
        .filter(|object| !object.is_empty())
        .ok_or_else(wrong)?;
    let color = |value: &Value| -> Option<[u8; 3]> {
        let parts = value.as_array().filter(|parts| parts.len() == 3)?;
        let channel = |value: &Value| value.as_u64().filter(|v| *v <= 255).map(|v| v as u8);
        Some([
            channel(&parts[0])?,
            channel(&parts[1])?,
            channel(&parts[2])?,
        ])
    };
    let mut classes = object
        .iter()
        .map(|(name, colors)| {
            let mut chars = name.chars();
            let (Some(class), None) = (chars.next(), chars.next()) else {
                return Err(wrong());
            };
            let colors = match color(colors) {
                Some(one) => vec![one],
                None => colors
                    .as_array()
                    .filter(|list| !list.is_empty())
                    .ok_or_else(wrong)?
                    .iter()
                    .map(|one| color(one).ok_or_else(wrong))
                    .collect::<Result<_, _>>()?,
            };
            Ok((class, colors))
        })
        .collect::<Result<Vec<_>, _>>()?;
    // In the order of their characters, whatever order the object was read in: the cell's class
    // among equal counts, and the fact's key, do not depend on it.
    classes.sort_by_key(|(class, _)| *class);
    Ok(classes)
}

pub(crate) fn rect_key(rect: &Rect) -> String {
    format!("{},{},{},{}", rect.x, rect.y, rect.w, rect.h)
}

fn rgb_key([r, g, b]: [u8; 3]) -> String {
    format!("{r},{g},{b}")
}

fn num(value: &Value) -> f64 {
    value.as_f64().unwrap_or(0.0)
}

/// The first number written in `text`.
pub(crate) fn first_number(text: &str) -> Option<f64> {
    numbers(text).into_iter().next()
}

/// The numbers written in `text`, in its order: each a sign, digits with `,` between thousands,
/// and a decimal part, as in `$59,800.50`; currency signs and words around them are left out.
fn numbers(text: &str) -> Vec<f64> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(start) = (at..chars.len()).find(|&i| chars[i].is_ascii_digit()) {
        let mut digits = String::new();
        if start > 0 && chars[start - 1] == '-' {
            digits.push('-');
        }
        at = start;
        while at < chars.len() {
            let c = chars[at];
            let next_is_digit = chars.get(at + 1).is_some_and(char::is_ascii_digit);
            match c {
                '0'..='9' => digits.push(c),
                ',' if next_is_digit => {}
                '.' if next_is_digit && !digits.contains('.') => digits.push('.'),
                _ => break,
            }
            at += 1;
        }
        found.extend(digits.parse::<f64>().ok());
    }
    found
}
